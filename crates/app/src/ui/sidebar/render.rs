use super::*;

/// Placeholder rows for the sidebar while the repository is being opened.
///
/// It keeps the shape the sidebar is about to have — one expanded branch group
/// with a few rows, then the collapsed groups — so the panel does not change
/// height when the real list arrives.
pub(super) fn sidebar_skeleton() -> gpui_kit::AnyElement {
    div()
        .debug_selector(|| "sidebar-loading".into())
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .p_1()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .h_7()
                        .px_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Skeleton::new()
                                .w(px(10.0))
                                .h(px(10.0))
                                .rounded_sm()
                                .secondary(),
                        )
                        .child(Skeleton::new().w(px(58.0)).h(px(9.0)).rounded_sm()),
                )
                .children((0..5).map(|row| {
                    let width = 0.42 + ((row * 3) % 4) as f32 * 0.09;
                    div().h_6().pl(px(18.0)).pr_1().flex().items_center().child(
                        Skeleton::new()
                            .w(relative(width))
                            .h(px(9.0))
                            .rounded_sm()
                            .secondary(),
                    )
                })),
        )
        .children((0..8).map(|_| {
            div()
                .h_7()
                .px_1()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Skeleton::new()
                        .w(px(10.0))
                        .h(px(10.0))
                        .rounded_sm()
                        .secondary(),
                )
                .child(Skeleton::new().w(px(70.0)).h(px(9.0)).rounded_sm())
        }))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_sidebar<V: Render>(
    view_entity: Entity<SidebarView>,
    tab_entity: Entity<RepoTab>,
    host: SidebarHost,
    data: SidebarRenderData<'_>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> gpui_kit::AnyElement {
    let colors = cx.theme().colors;
    let group = data.key.active_group;
    let is_branches_panel = group == SidebarGroup::Local;
    let cached = &data.groups[group.index()];
    let remote_cached = &data.groups[SidebarGroup::Remote.index()];
    let search_query = data.key.search_query(group).trim();
    let search_active = !search_query.is_empty();
    let group_match_count = |g: &GroupCache| {
        if search_active {
            g.filtered_leaf_count
        } else {
            g.leaf_count
        }
    };
    let match_count = if is_branches_panel {
        group_match_count(cached) + group_match_count(remote_cached)
    } else {
        group_match_count(cached)
    };
    let on_clear_search = host.on_clear_search.clone();
    let on_set_search_options = host.on_set_search_options.clone();
    let search_options = data.key.search_options;
    let search_error = githunk_git_core::CompiledSearchQuery::compile(
        data.key.search_query(group),
        search_options,
    )
    .err();
    let search_input = data.search_input;
    let selection_view = view_entity.clone();
    let (tab_loading, local_loading, remote_loading) = {
        let tab = tab_entity.read(cx);
        let init_loading = tab.loading && tab.snapshot.is_none();
        let local_l = init_loading || tab.is_local_refs_loading();
        let remote_l = init_loading || tab.is_remote_refs_loading();
        let active_l = if init_loading {
            true
        } else {
            match group {
                SidebarGroup::Local => local_l && remote_l,
                SidebarGroup::Remote | SidebarGroup::Tags => remote_l,
                SidebarGroup::Stashes | SidebarGroup::Worktrees | SidebarGroup::Submodules => {
                    tab.is_working_tree_loading()
                }
            }
        };
        (active_l, local_l, remote_l)
    };
    let actions = SidebarActions {
        tab: tab_entity.clone(),
        host: host.clone(),
        on_select: Rc::new(move |id, cx: &mut App| {
            selection_view.update(cx, |view, cx| {
                view.select_entry(id, false, cx);
            });
        }),
        compact: false,
    };
    let header = if is_branches_panel {
        div()
            .id(header_id(data.key.tab_id, group))
            .debug_selector(|| "sidebar-header-branches".into())
            .h_9()
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .gap_1p5()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .child(
                Icon::new(AssetIconName::GitBranch)
                    .size_3p5()
                    .flex_none()
                    .text_color(colors.muted_foreground),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.foreground)
                    .child(crate::t!("sidebar.branches").to_string()),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(colors.muted_foreground)
                    .child(match_count.to_string()),
            )
            .into_any_element()
    } else {
        render_panel_header(
            header_id(data.key.tab_id, group),
            group,
            match_count,
            actions.clone(),
            view_entity.clone(),
            data.context_menu_entry.clone(),
            window,
            cx,
        )
    };
    let render_group_body = |target_group: SidebarGroup,
                             group_cache: &GroupCache,
                             is_loading: bool,
                             cx: &mut Context<V>|
     -> gpui_kit::AnyElement {
        if is_loading {
            sidebar_skeleton()
        } else if search_active && group_cache.filtered_leaf_count == 0 {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .px_3()
                .child(
                    div()
                        .debug_selector(|| "sidebar-search-empty".into())
                        .text_color(colors.muted_foreground)
                        .child(crate::t!("sidebar.search_no_results").to_string()),
                )
                .into_any_element()
        } else if group_cache.visible_indices.is_empty() {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .px_3()
                .child(
                    div()
                        .text_color(colors.muted_foreground.opacity(0.75))
                        .child(crate::t!("sidebar.empty_group").to_string()),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .py_1()
                .child(render_entries(
                    data.key,
                    target_group,
                    group_cache.entries.clone(),
                    group_cache.visible_indices.clone(),
                    group_cache.visible_sizes.clone(),
                    group_cache.scroll_handle.clone(),
                    data.selected_id.clone(),
                    actions.clone(),
                    view_entity.clone(),
                    data.context_menu_entry.clone(),
                    SidebarScope::Inline,
                    cx,
                ))
                .into_any_element()
        }
    };
    let body = if is_branches_panel {
        let local_count = group_match_count(cached);
        let remote_count = group_match_count(remote_cached);
        let local_body = render_group_body(SidebarGroup::Local, cached, local_loading, cx);
        let remote_body =
            render_group_body(SidebarGroup::Remote, remote_cached, remote_loading, cx);

        let toggle_local_view = view_entity.clone();
        let on_toggle_local: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
            toggle_local_view.update(cx, |view, cx| {
                view.local_branches_collapsed = !view.local_branches_collapsed;
                view.sync_cache_visibility(cx);
                cx.notify();
            });
        });
        let toggle_remote_view = view_entity.clone();
        let on_toggle_remote: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
            toggle_remote_view.update(cx, |view, cx| {
                view.remote_branches_collapsed = !view.remote_branches_collapsed;
                view.sync_cache_visibility(cx);
                cx.notify();
            });
        });

        let add_remote_label = crate::t!("sidebar.add_remote").to_string();
        let on_add_remote = host.on_add_remote.clone();
        let add_remote_tab = tab_entity.clone();
        let add_remote_btn = Button::new(("sidebar-branches-add-remote", data.key.tab_id))
            .icon(Icon::new(AssetIconName::Plus))
            .small()
            .ghost()
            .p_0()
            .focus_ring(false)
            .flex_none()
            .debug_selector(|| "sidebar-remote-add".into())
            .accessibility_label(add_remote_label.clone())
            .tooltip(add_remote_label)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let on_add_remote = on_add_remote.clone();
                let tab = add_remote_tab.clone();
                crate::ui::remote_dialog::open_add_remote_dialog(
                    &add_remote_tab,
                    Rc::new(move |name, fetch_url, push_url, cx| {
                        on_add_remote(tab.clone(), name, fetch_url, push_url, cx);
                    }),
                    window,
                    cx,
                );
            })
            .into_any_element();

        let local_header = crate::ui::collapsible_section_header(
            ("sidebar-local-pane-header", data.key.tab_id),
            crate::t!("sidebar.local").to_string(),
            Some("sidebar-header-local"),
            Some(local_count),
            data.local_branches_collapsed,
            on_toggle_local,
            None,
            colors,
        );
        let remote_menu_tab = tab_entity.clone();
        let remote_menu_host = host.clone();
        let remote_header = {
            use gpui_kit::component::menu::ContextMenuExt as _;
            div()
                .w_full()
                .id(("sidebar-remote-pane-header-wrap", data.key.tab_id))
                .context_menu(move |menu, window, cx| {
                    let target = menu_target_for(
                        &remote_menu_tab,
                        &remote_menu_host,
                        SidebarTarget::RemoteGroup,
                    );
                    build_sidebar_context_menu(menu, &target, window, cx)
                })
                .occlude(true)
                .child(crate::ui::collapsible_section_header(
                    ("sidebar-remote-pane-header", data.key.tab_id),
                    crate::t!("sidebar.remote").to_string(),
                    Some("sidebar-header-remote"),
                    Some(remote_count),
                    data.remote_branches_collapsed,
                    on_toggle_remote,
                    Some(add_remote_btn),
                    colors,
                ))
                .into_any_element()
        };

        let panes = vec![
            crate::ui::AccordionPane {
                id: "sb-local-branches",
                header: local_header,
                body: Some(local_body),
                expanded: !data.local_branches_collapsed,
                min_height: 80.0,
                max_height: None,
            },
            crate::ui::AccordionPane {
                id: "sb-remote-branches",
                header: remote_header,
                body: Some(remote_body),
                expanded: !data.remote_branches_collapsed,
                min_height: 80.0,
                max_height: None,
            },
        ];
        div()
            .id(("sidebar-groups", data.key.tab_id))
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(crate::ui::render_accordion_pane_stack(
                "sidebar-branches-pane-stack",
                data.branches_pane_stack,
                panes,
                cx,
            ))
            .into_any_element()
    } else {
        div()
            .id(("sidebar-groups", data.key.tab_id))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(render_group_body(group, cached, tab_loading, cx))
            .into_any_element()
    };
    div()
        .debug_selector(|| "workspace-sidebar".into())
        .size_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(colors.sidebar)
        .border_r_1()
        .border_color(colors.border)
        .child(header)
        .child({
            let on_toggle_case = on_set_search_options.clone();
            let on_toggle_word = on_set_search_options.clone();
            let on_toggle_regex = on_set_search_options.clone();
            let has_error = search_error.is_some();
            let regex_tooltip = search_error
                .clone()
                .unwrap_or_else(|| crate::t!("diff.search_regex").to_string());
            div()
                .flex_shrink_0()
                .min_w_0()
                .flex()
                .items_center()
                .gap_1()
                .py_1p5()
                .px_2()
                .border_b_1()
                .border_color(if has_error {
                    colors.danger
                } else {
                    colors.sidebar_border
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(|| "sidebar-search-control".into())
                        .key_context("SidebarSearch")
                        .on_action(move |_: &crate::actions::ClearSidebarSearch, window, cx| {
                            on_clear_search(window, cx);
                        })
                        .when_some(search_input, |this, search_input| {
                            this.child(
                                Input::new(search_input)
                                    .id("sidebar-search-input")
                                    .aria_label(crate::t!("sidebar.search_placeholder").to_string())
                                    .prefix(
                                        Icon::new(AssetIconName::Search)
                                            .size_3p5()
                                            .text_color(colors.muted_foreground),
                                    )
                                    .cleanable(true)
                                    .w_full()
                                    .when(search_active, |input| {
                                        input.suffix(
                                            div()
                                                .debug_selector(|| "sidebar-search-count".into())
                                                .text_color(if has_error {
                                                    colors.danger
                                                } else {
                                                    colors.muted_foreground
                                                })
                                                .whitespace_nowrap()
                                                .child(match_count.to_string()),
                                        )
                                    }),
                            )
                        }),
                )
                .child(
                    Button::new("sidebar-search-case")
                        .label("Aa")
                        .xsmall()
                        .when(search_options.case_sensitive, |b| b.secondary())
                        .when(!search_options.case_sensitive, |b| b.ghost())
                        .toggled(search_options.case_sensitive)
                        .tooltip(crate::t!("diff.search_match_case").to_string())
                        .debug_selector(|| "sidebar-search-case".into())
                        .on_click(move |_, _, cx| {
                            let mut next = search_options;
                            next.case_sensitive = !next.case_sensitive;
                            on_toggle_case(next, cx);
                        }),
                )
                .child(
                    Button::new("sidebar-search-word")
                        .label("ab")
                        .xsmall()
                        .when(search_options.whole_word, |b| b.secondary())
                        .when(!search_options.whole_word, |b| b.ghost())
                        .toggled(search_options.whole_word)
                        .tooltip(crate::t!("diff.search_whole_word").to_string())
                        .debug_selector(|| "sidebar-search-word".into())
                        .on_click(move |_, _, cx| {
                            let mut next = search_options;
                            next.whole_word = !next.whole_word;
                            on_toggle_word(next, cx);
                        }),
                )
                .child(
                    Button::new("sidebar-search-regex")
                        .label(".*")
                        .xsmall()
                        .when(search_options.regex, |b| b.secondary())
                        .when(!search_options.regex, |b| b.ghost())
                        .toggled(search_options.regex)
                        .tooltip(regex_tooltip)
                        .debug_selector(|| "sidebar-search-regex".into())
                        .on_click(move |_, _, cx| {
                            let mut next = search_options;
                            next.regex = !next.regex;
                            on_toggle_regex(next, cx);
                        }),
                )
        })
        .when(is_branches_panel, |this| {
            let scope_mode = data.key.history_scope_mode;
            let has_manual_filter = !data.key.history_visibility.is_empty();
            let all_commits_active = !has_manual_filter
                && scope_mode == crate::workspaces::HistoryScopeMode::AllBranches;
            let on_all_commits = host.on_set_history_scope.clone();
            let all_commits_tab = tab_entity.clone();
            let scope_options = [
                (
                    crate::workspaces::HistoryScopeMode::CurrentBranch,
                    "sidebar-scope-current",
                    crate::t!("sidebar.scope_current").to_string(),
                    crate::t!("sidebar.scope_current_tooltip").to_string(),
                ),
                (
                    crate::workspaces::HistoryScopeMode::CurrentBranchWithRemote,
                    "sidebar-scope-current-remote",
                    crate::t!("sidebar.scope_current_remote").to_string(),
                    crate::t!("sidebar.scope_current_remote_tooltip").to_string(),
                ),
                (
                    crate::workspaces::HistoryScopeMode::AllBranches,
                    "sidebar-scope-all",
                    crate::t!("sidebar.scope_all").to_string(),
                    crate::t!("sidebar.scope_all_tooltip").to_string(),
                ),
            ];
            let switcher_buttons = scope_options.into_iter().map(|(mode, id, label, tip)| {
                let active = !has_manual_filter && scope_mode == mode;
                let on_set_scope = host.on_set_history_scope.clone();
                let scope_tab = tab_entity.clone();
                Button::new((id, data.key.tab_id))
                    .debug_selector(move || id.to_string())
                    .xsmall()
                    .ghost()
                    .compact()
                    .focus_ring(false)
                    .flex_1()
                    .min_w_0()
                    .rounded_sm()
                    .when(active, |b| {
                        b.bg(colors.background)
                            .text_color(colors.foreground)
                            .font_weight(FontWeight::MEDIUM)
                            .shadow_xs()
                    })
                    .when(!active, |b| b.text_color(colors.muted_foreground))
                    .tooltip(tip)
                    .child(div().truncate().text_xs().child(label))
                    .on_click(move |_, _, cx| {
                        on_set_scope(&scope_tab, mode, true, cx);
                    })
            });
            this.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_2()
                    .py_1p5()
                    .border_b_1()
                    .border_color(colors.sidebar_border)
                    .child(
                        Button::new(("sidebar-all-commits", data.key.tab_id))
                            .debug_selector(|| "sidebar-all-commits".into())
                            .ghost()
                            .focus_ring(false)
                            .w_full()
                            .h(rems(ROW_HEIGHT))
                            .px_2()
                            .py_0()
                            .justify_start()
                            .gap_1p5()
                            .rounded_sm()
                            .when(all_commits_active, |b| {
                                b.bg(colors.accent)
                                    .text_color(colors.accent_foreground)
                                    .font_weight(FontWeight::MEDIUM)
                            })
                            .when(!all_commits_active, |b| b.text_color(colors.foreground))
                            .tooltip(crate::t!("sidebar.scope_all_tooltip").to_string())
                            .child(
                                Icon::new(AssetIconName::GitBranch)
                                    .size_3()
                                    .flex_none()
                                    .text_color(if all_commits_active {
                                        colors.accent_foreground
                                    } else {
                                        colors.muted_foreground
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_left()
                                    .child(crate::t!("sidebar.all_commits").to_string()),
                            )
                            .on_click(move |_, _, cx| {
                                on_all_commits(
                                    &all_commits_tab,
                                    crate::workspaces::HistoryScopeMode::AllBranches,
                                    true,
                                    cx,
                                );
                            }),
                    )
                    .child(
                        div()
                            .debug_selector(|| "sidebar-history-scope-switcher".into())
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .p_0p5()
                            .rounded_md()
                            .bg(colors.secondary.opacity(0.45))
                            .children(switcher_buttons),
                    ),
            )
        })
        .child(body)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_entries<V: Render>(
    key: &SidebarKey,
    group: SidebarGroup,
    entries: Rc<Vec<SidebarEntry>>,
    visible_indices: Rc<Vec<usize>>,
    sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    scroll_handle: VirtualListScrollHandle,
    selected_id: Option<ElementId>,
    actions: SidebarActions,
    owner: Entity<SidebarView>,
    context_menu_entry: Option<ElementId>,
    scope: SidebarScope,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let tab = actions.tab;
    let host = actions.host;
    let on_select = actions.on_select;
    let compact = actions.compact;
    let search_query = SharedString::from(key.search_query(group).trim().to_owned());
    let search_options = key.search_options;
    let visibility = key.history_visibility.clone();
    let scroll_owner = owner.clone();
    div()
        .w_full()
        .flex_1()
        .min_h_0()
        .on_scroll(move |event, _, cx| {
            // A trackpad reports scroll events with no travel, including right
            // after a two-finger click. Closing on those dismissed the menu the
            // same press had just opened, which looked like a flash.
            if scroll_delta_is_zero(event.delta) {
                return;
            }
            if scroll_owner.read(cx).context_menu_entry.is_some() {
                scroll_owner.update(cx, |view, cx| {
                    view.context_menu_entry = None;
                    cx.notify();
                });
            }
        })
        .child(
            v_virtual_list(
                cx.entity(),
                scope.id(ElementId::Name(
                    format!("sidebar-group-{}-{:?}", key.tab_id, group).into(),
                )),
                sizes,
                move |_, range, window, cx| {
                    visible_indices
                        .get(range)
                        .map(|indices| {
                            indices
                                .iter()
                                .filter_map(|&index| entries.get(index))
                                .map(|entry| {
                                    render_entry(
                                        entry.clone(),
                                        scope.id(entry.id.clone()),
                                        selected_id.as_ref() == Some(&entry.id),
                                        compact,
                                        search_query.as_ref(),
                                        search_options,
                                        &visibility,
                                        tab.clone(),
                                        host.clone(),
                                        on_select.clone(),
                                        owner.downgrade(),
                                        context_menu_entry.clone(),
                                        window,
                                        cx,
                                    )
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                },
            )
            .track_scroll(&scroll_handle),
        )
}

fn open_add_submodule_dialog(
    tab: &Entity<RepoTab>,
    on_run_git_action: SidebarRunGitActionFn,
    window: &mut Window,
    cx: &mut App,
) {
    let url_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("submodule_dialog.url_placeholder").to_string())
    });
    let path_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("submodule_dialog.path_placeholder").to_string())
    });
    let validation_error = cx.new(|_| Option::<String>::None);
    let submit_tab = tab.clone();
    let tab = tab.clone();
    let submit_url = url_input.clone();
    let submit_path = path_input.clone();
    let submit_error = validation_error.clone();
    let submit = move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
        let url = submit_url.read(cx).value().trim().to_string();
        if url.is_empty() {
            submit_error.update(cx, |error, cx| {
                *error = Some(crate::t!("submodule_dialog.url_required").to_string());
                cx.notify();
            });
            return false;
        }
        if url.starts_with('-') {
            submit_error.update(cx, |error, cx| {
                *error = Some(crate::t!("remote_dialog.url_invalid").to_string());
                cx.notify();
            });
            return false;
        }
        let path = submit_path.read(cx).value().trim().to_string();
        let path = (!path.is_empty()).then_some(path);
        submit_error.update(cx, |error, cx| {
            *error = None;
            cx.notify();
        });
        let worktree = submit_tab.read(cx).active_worktree.clone();
        on_run_git_action(
            submit_tab.clone(),
            SidebarGitAction::AddSubmodule { url, path },
            worktree,
            window,
            cx,
        );
        true
    };

    window.defer(cx, move |window, cx| {
        let focus_target = url_input.clone();
        window.defer(cx, move |window, cx| {
            focus_target.read(cx).focus_handle(cx).focus(window, cx);
        });
        window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let error_message = validation_error.read(cx).clone();
            let submit = submit.clone();
            dialog
                .title(crate::t!("submodule_dialog.add_title").to_string())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .text_sm()
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_color(colors.foreground)
                                        .child(crate::t!("submodule_dialog.url_label")),
                                )
                                .child(
                                    Input::new(&url_input)
                                        .id("submodule-url-input")
                                        .aria_label(
                                            crate::t!("submodule_dialog.url_label").to_string(),
                                        )
                                        .prefix(Icon::new(AssetIconName::Link))
                                        .cleanable(true)
                                        .w_full(),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_color(colors.foreground)
                                        .child(crate::t!("submodule_dialog.path_label")),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            Input::new(&path_input)
                                                .id("submodule-path-input")
                                                .aria_label(
                                                    crate::t!("submodule_dialog.path_label")
                                                        .to_string(),
                                                )
                                                .prefix(Icon::new(AssetIconName::Folder))
                                                .cleanable(true)
                                                .flex_1()
                                                .min_w_0(),
                                        )
                                        .child({
                                            let browse_input = path_input.clone();
                                            let repo_root = tab.read(cx).active_worktree.clone();
                                            let browse_label =
                                                crate::t!("common.choose_directory").to_string();
                                            Button::new("submodule-path-browse")
                                                .icon(Icon::new(AssetIconName::FolderOpen))
                                                .outline()
                                                .flex_none()
                                                .tooltip(browse_label.clone())
                                                .accessibility_label(browse_label.clone())
                                                .on_click(move |_, window, cx| {
                                                    let browse_input = browse_input.clone();
                                                    let repo_root = repo_root.clone();
                                                    let paths = cx.prompt_for_paths(
                                                        gpui_kit::PathPromptOptions {
                                                            files: false,
                                                            directories: true,
                                                            multiple: false,
                                                            prompt: Some(
                                                                browse_label.clone().into(),
                                                            ),
                                                        },
                                                    );
                                                    let window_handle = window.window_handle();
                                                    cx.spawn(async move |cx| {
                                                        if let Ok(Ok(Some(mut paths))) = paths.await
                                                            && let Some(chosen) = paths.pop()
                                                        {
                                                            let canonical_root =
                                                                std::fs::canonicalize(&repo_root)
                                                                    .unwrap_or_else(|_| {
                                                                        repo_root.clone()
                                                                    });
                                                            let canonical_chosen =
                                                                std::fs::canonicalize(&chosen)
                                                                    .unwrap_or_else(|_| {
                                                                        chosen.clone()
                                                                    });
                                                            let display = canonical_chosen
                                                                .strip_prefix(&canonical_root)
                                                                .unwrap_or(&chosen)
                                                                .to_string_lossy()
                                                                .into_owned();
                                                            let _ = window_handle.update(
                                                                cx,
                                                                |_, window, cx| {
                                                                    browse_input.update(
                                                                        cx,
                                                                        |input, cx| {
                                                                            input.set_value(
                                                                                display, window, cx,
                                                                            );
                                                                        },
                                                                    );
                                                                },
                                                            );
                                                        }
                                                    })
                                                    .detach();
                                                })
                                        }),
                                ),
                        )
                        .when_some(error_message, |container, message| {
                            container.child(
                                div()
                                    .id("submodule-dialog-error")
                                    .text_color(colors.danger)
                                    .child(message),
                            )
                        }),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            DialogClose::new().trigger(|button| {
                                button.label(crate::t!("common.cancel").to_string())
                            }),
                        )
                        .child(
                            DialogAction::new().child(
                                Button::new("submodule-dialog-submit")
                                    .primary()
                                    .label(crate::t!("submodule_dialog.add_submit").to_string()),
                            ),
                        ),
                )
                .on_ok(move |event, window, cx| submit(event, window, cx))
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_panel_header<V: Render>(
    id: ElementId,
    group: SidebarGroup,
    count: usize,
    actions: SidebarActions,
    owner: Entity<SidebarView>,
    context_menu_entry: Option<ElementId>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> gpui_kit::AnyElement {
    let colors = cx.theme().colors;
    let tab = actions.tab.clone();
    let host = actions.host.clone();
    let add_button = match group {
        SidebarGroup::Remote => {
            let add_label = crate::t!("sidebar.add_remote").to_string();
            let on_add_remote = host.on_add_remote.clone();
            let add_tab = tab.clone();
            Some(
                Button::new(namespaced_id(&id, "add-remote"))
                    .icon(Icon::new(AssetIconName::Plus))
                    .small()
                    .ghost()
                    .p_0()
                    .focus_ring(false)
                    .flex_none()
                    .debug_selector(|| "sidebar-remote-add".into())
                    .accessibility_label(add_label.clone())
                    .tooltip(add_label)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let on_add_remote = on_add_remote.clone();
                        let tab = add_tab.clone();
                        crate::ui::remote_dialog::open_add_remote_dialog(
                            &add_tab,
                            Rc::new(move |name, fetch_url, push_url, cx| {
                                on_add_remote(tab.clone(), name, fetch_url, push_url, cx);
                            }),
                            window,
                            cx,
                        );
                    }),
            )
        }
        SidebarGroup::Worktrees => {
            let add_label = crate::t!("sidebar.add_worktree").to_string();
            let commit_menu_host = host.commit_menu_host.clone();
            let add_tab = tab.clone();
            Some(
                Button::new(namespaced_id(&id, "add-worktree"))
                    .icon(Icon::new(AssetIconName::Plus))
                    .small()
                    .ghost()
                    .p_0()
                    .focus_ring(false)
                    .flex_none()
                    .debug_selector(|| "sidebar-worktree-add".into())
                    .accessibility_label(add_label.clone())
                    .tooltip(add_label)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        crate::ui::commit_menu::open_worktree_dialog_for_tab(
                            &add_tab,
                            &commit_menu_host,
                            window,
                            cx,
                        );
                    }),
            )
        }
        SidebarGroup::Submodules => {
            let add_label = crate::t!("sidebar.add_submodule").to_string();
            let on_run_git_action = host.on_run_git_action.clone();
            let add_tab = tab.clone();
            Some(
                Button::new(namespaced_id(&id, "add-submodule"))
                    .icon(Icon::new(AssetIconName::Plus))
                    .small()
                    .ghost()
                    .p_0()
                    .focus_ring(false)
                    .flex_none()
                    .debug_selector(|| "sidebar-submodule-add".into())
                    .accessibility_label(add_label.clone())
                    .tooltip(add_label)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        open_add_submodule_dialog(&add_tab, on_run_git_action.clone(), window, cx);
                    }),
            )
        }
        _ => None,
    };

    let header = div()
        .id(id.clone())
        .debug_selector(move || header_selector(group).to_string())
        .h_9()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .gap_1p5()
        .border_b_1()
        .border_color(colors.sidebar_border)
        .child(
            Icon::new(group.icon())
                .size_3p5()
                .flex_none()
                .text_color(colors.muted_foreground),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .child(group.title()),
        )
        .child(
            div()
                .flex_none()
                .text_color(colors.muted_foreground)
                .child(count.to_string()),
        )
        .when_some(add_button, |this, button| this.child(button));

    if group != SidebarGroup::Remote {
        return header.into_any_element();
    }

    let entry_id = namespaced_id(&id, "sidebar-header-menu");
    let open = context_menu_entry.as_ref() == Some(&entry_id);
    let ui_state = window.use_keyed_state(namespaced_id(&id, "sidebar-header-ui"), cx, |_, cx| {
        let focus = cx.new(|cx| SidebarEntryFocus(cx.focus_handle()));
        SidebarEntryUiState {
            focus: focus.read(cx).0.clone(),
            menu: None,
            menu_at: point(px(0.), px(0.)),
            epoch: 0,
            bounds: Rc::new(Cell::new(Bounds::default())),
            deferred: None,
            subscription: None,
        }
    });
    let focus = ui_state.read(cx).focus.clone();
    let bounds_slot = ui_state.read(cx).bounds.clone();
    let pointer_owner = owner.downgrade();
    let pointer_entry = entry_id.clone();
    let pointer_state = ui_state.clone();
    let pointer_target = menu_target_for(&tab, &host, SidebarTarget::RemoteGroup);
    let keyboard_owner = owner.downgrade();
    let keyboard_entry = entry_id;
    let keyboard_state = ui_state.clone();
    let keyboard_target = menu_target_for(&tab, &host, SidebarTarget::RemoteGroup);

    let header = header
        .relative()
        .track_focus(&focus)
        .child(
            canvas(move |bounds, _, _| bounds_slot.set(bounds), |_, _, _, _| {})
                .absolute()
                .size_full()
                .top_0()
                .left_0(),
        )
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            window.prevent_default();
            let Some(owner) = pointer_owner.upgrade() else {
                return;
            };
            open_sidebar_context_menu(
                owner,
                pointer_entry.clone(),
                pointer_state.clone(),
                pointer_target.clone(),
                event.position,
                window,
                cx,
            );
        })
        .on_key_down(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            let menu_key = (key == "f10" && event.keystroke.modifiers.shift)
                || key == "menu"
                || key == "contextmenu";
            if !menu_key {
                return;
            }
            let Some(owner) = keyboard_owner.upgrade() else {
                return;
            };
            let is_open = owner.read(cx).context_menu_entry.as_ref() == Some(&keyboard_entry);
            cx.stop_propagation();
            window.prevent_default();
            if is_open {
                owner.update(cx, |view, cx| {
                    view.context_menu_entry = None;
                    cx.notify();
                });
                return;
            }
            let row = keyboard_state.read(cx).bounds.get();
            open_sidebar_context_menu(
                owner,
                keyboard_entry.clone(),
                keyboard_state.clone(),
                keyboard_target.clone(),
                row.bottom_left(),
                window,
                cx,
            );
        });
    let menu = ui_state.read(cx).menu.clone();
    let menu_at = ui_state.read(cx).menu_at;
    if open && let Some(menu) = menu {
        return header
            .child(
                deferred(
                    anchored()
                        .position(menu_at)
                        .offset(point(px(2.), px(2.)))
                        .snap_to_window_with_margin(px(8.))
                        .anchor(Anchor::TopLeft)
                        .child(menu),
                )
                .with_priority(gpui_kit::base::POPUP_PRIORITY),
            )
            .into_any_element();
    }
    header.into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_header(
    id: ElementId,
    group: SidebarGroup,
    count: usize,
    collapsed: bool,
    actions: SidebarActions,
    hide_count_group: Option<(SharedString, bool)>,
    cx: &App,
) -> Button {
    let compact = actions.compact;
    let tab = actions.tab;
    let on_notify = actions.host.on_notify;
    let expanded = !collapsed;
    let title = group.title();
    let action = if expanded {
        crate::t!("sidebar.collapse_group")
    } else {
        crate::t!("sidebar.expand_group")
    };
    let colors = cx.theme().colors;
    let label = if compact {
        crate::t!("sidebar.show_group", title = title, count = count).to_string()
    } else {
        crate::t!("sidebar.group_action", action = action, title = title).to_string()
    };
    Button::new(id)
        .ghost()
        .focus_ring(false)
        .w_full()
        .h(rems(HEADER_HEIGHT))
        .flex_shrink_0()
        .border_1()
        .border_color(cx.theme().transparent)
        .focus_visible(|this| this.border_color(colors.ring))
        .when(compact, |this| {
            this.p_0()
                .gap_0()
                .justify_center()
                .selected(expanded)
                .child(
                    Icon::new(group.icon())
                        .size_3p5()
                        .flex_none()
                        .text_color(if expanded {
                            colors.accent_foreground
                        } else {
                            colors.muted_foreground
                        }),
                )
        })
        .when(!compact, |this| {
            let text_color = if expanded {
                colors.foreground
            } else {
                colors.muted_foreground
            };
            let icon_color = if expanded {
                colors.foreground
            } else {
                colors.muted_foreground.opacity(0.75)
            };
            this.rounded_none()
                .border_0()
                .px_2p5()
                .py_0()
                .gap_1()
                .text_color(text_color)
                .when(expanded, |this| this.bg(colors.accent.opacity(0.65)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Icon::new(group.icon())
                                .size_3p5()
                                .flex_none()
                                .text_color(icon_color),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .text_start(cx)
                                .child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(title),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(colors.muted_foreground)
                                .when_some(hide_count_group, |this, (group_name, hidden)| {
                                    this.when(hidden, |this| this.opacity(0.))
                                        .group_hover(group_name, |this| this.opacity(0.))
                                })
                                .child(count.to_string()),
                        ),
                )
        })
        .accessibility_label(label)
        .aria_expanded(expanded)
        .on_click(move |_, _, cx| {
            if compact {
                return;
            }
            tab.update(cx, |tab, cx| {
                tab.toggle_sidebar_group(group);
                cx.notify();
            });
            on_notify(cx);
        })
}

pub(super) fn highlighted_sidebar_text(
    text: &SharedString,
    full_search_text: Option<&str>,
    is_folder: bool,
    query: &str,
    options: githunk_git_core::SearchOptions,
    selected_or_active: bool,
    colors: ThemeColor,
) -> gpui_kit::AnyElement {
    let query = query.trim();
    if query.is_empty() || text.is_empty() {
        return text.clone().into_any_element();
    }

    let ranges = if options.is_default() {
        sidebar_highlight_ranges(text.as_ref(), full_search_text, is_folder, query)
    } else {
        githunk_git_core::search_match_ranges(text.as_ref(), query, options).unwrap_or_default()
    };
    if ranges.is_empty() {
        return text.clone().into_any_element();
    }

    let style = if selected_or_active {
        HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            background_color: Some(colors.primary.opacity(0.28)),
            ..Default::default()
        }
    } else {
        HighlightStyle {
            color: Some(colors.list_highlight_foreground),
            font_weight: Some(FontWeight::SEMIBOLD),
            background_color: Some(colors.list_highlight_foreground.opacity(0.14)),
            ..Default::default()
        }
    };
    StyledText::new(text.clone())
        .with_highlights(ranges.into_iter().map(|range| (range, style)))
        .into_any_element()
}

pub(super) fn sidebar_highlight_ranges(
    text: &str,
    full_search_text: Option<&str>,
    is_folder: bool,
    query: &str,
) -> Vec<std::ops::Range<usize>> {
    if !is_folder && let Some(ranges) = githunk_git_core::fuzzy_match_ranges(text, query) {
        return ranges;
    }

    if !is_folder
        && let Some(full) = full_search_text
        && let Some(prefix_len) = full.len().checked_sub(text.len())
        && full.is_char_boundary(prefix_len)
        && &full[prefix_len..] == text
        && let Some(full_ranges) = githunk_git_core::fuzzy_match_ranges(full, query)
    {
        let projected: Vec<std::ops::Range<usize>> = full_ranges
            .into_iter()
            .filter_map(|range| {
                let end = range.end.checked_sub(prefix_len)?;
                if end == 0 {
                    return None;
                }
                let start = range.start.saturating_sub(prefix_len);
                (text.is_char_boundary(start) && text.is_char_boundary(end) && start < end)
                    .then_some(start..end)
            })
            .collect();
        if !projected.is_empty() {
            return projected;
        }
    }

    let mut token_ranges = Vec::new();
    for token in query.split_whitespace() {
        if let Some(ranges) = githunk_git_core::fuzzy_match_ranges(text, token) {
            token_ranges.extend(ranges);
        }
    }
    token_ranges.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.end.cmp(&b.end)));
    let mut merged: Vec<std::ops::Range<usize>> = Vec::with_capacity(token_ranges.len());
    for range in token_ranges {
        if let Some(last) = merged.last_mut()
            && last.end >= range.start
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EntryVisibilityState {
    Normal,
    Soloed,
    Hidden,
}

pub(super) fn entry_visibility_state(
    entry: &SidebarEntry,
    visibility: &HistoryVisibility,
) -> EntryVisibilityState {
    if let Some(host) = &entry.remote_host {
        let target = VisibilityTarget::Remote(host.clone());
        if visibility.is_soloed(&target) {
            return EntryVisibilityState::Soloed;
        }
        if visibility.is_hidden(&target) {
            return EntryVisibilityState::Hidden;
        }
        return EntryVisibilityState::Normal;
    }
    if let Some(SidebarTarget::Branch(name)) = &entry.target {
        if entry.group == SidebarGroup::Remote {
            let branch_target = VisibilityTarget::RemoteBranch(name.clone());
            if visibility.is_soloed(&branch_target) {
                return EntryVisibilityState::Soloed;
            }
            let host_hidden = name.split_once('/').is_some_and(|(remote, _)| {
                visibility.is_hidden(&VisibilityTarget::Remote(remote.to_owned()))
            });
            if visibility.is_hidden(&branch_target) || host_hidden {
                return EntryVisibilityState::Hidden;
            }
        } else if entry.group == SidebarGroup::Local {
            let branch_target = VisibilityTarget::LocalBranch(name.clone());
            if visibility.is_soloed(&branch_target) {
                return EntryVisibilityState::Soloed;
            }
            if visibility.is_hidden(&branch_target) {
                return EntryVisibilityState::Hidden;
            }
        }
    }
    EntryVisibilityState::Normal
}

pub(super) fn compact_status_count(count: usize) -> String {
    if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

pub(super) fn entry_leading_icon(
    group: SidebarGroup,
    worktree_meta: Option<WorktreeEntryMeta>,
    selected_or_active: bool,
    colors: ThemeColor,
) -> Icon {
    match (group, worktree_meta) {
        (SidebarGroup::Worktrees, Some(meta)) => {
            if meta.is_main {
                Icon::new(AssetIconName::House)
                    .size_3()
                    .flex_none()
                    .when(!selected_or_active, |icon| {
                        icon.text_color(colors.muted_foreground)
                    })
            } else {
                Icon::new(AssetIconName::FolderGit2)
                    .size_3()
                    .flex_none()
                    .when(!selected_or_active, |icon| icon.text_color(colors.primary))
            }
        }
        _ => Icon::new(group.icon()).size_3().flex_none(),
    }
}

pub(super) fn render_worktree_indicators(
    meta: WorktreeEntryMeta,
    selected_or_active: bool,
    colors: ThemeColor,
) -> Option<gpui_kit::AnyElement> {
    if meta.ahead == 0 && meta.behind == 0 && meta.uncommitted_changes == 0 {
        return None;
    }
    let mut row = div().flex_none().h_full().flex().items_center().gap_1p5();
    if meta.ahead > 0 {
        row = row.child(
            div()
                .flex_none()
                .text_color(if selected_or_active {
                    colors.accent_foreground
                } else {
                    colors.info
                })
                .child(format!("{}↑", compact_status_count(meta.ahead))),
        );
    }
    if meta.behind > 0 {
        row = row.child(
            div()
                .flex_none()
                .text_color(if selected_or_active {
                    colors.accent_foreground
                } else {
                    colors.muted_foreground
                })
                .child(format!("{}↓", compact_status_count(meta.behind))),
        );
    }
    if meta.uncommitted_changes > 0 {
        let color = if selected_or_active {
            colors.accent_foreground
        } else {
            colors.warning
        };
        row = row.child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_0p5()
                .text_color(color)
                .child(Icon::new(AssetIconName::FilePenLine).size_3())
                .child(compact_status_count(meta.uncommitted_changes)),
        );
    }
    Some(row.into_any_element())
}

pub(super) fn render_submodule_indicators(
    meta: SubmoduleEntryMeta,
    selected_or_active: bool,
    colors: ThemeColor,
) -> Option<gpui_kit::AnyElement> {
    if meta.initialized && !meta.dirty && !meta.conflicted {
        return None;
    }
    let mut row = div().flex_none().h_full().flex().items_center().gap_1();
    if !meta.initialized {
        let color = if selected_or_active {
            colors.accent_foreground
        } else {
            colors.muted_foreground
        };
        row = row.child(
            div()
                .flex_none()
                .px_1()
                .rounded_sm()
                .border_1()
                .border_color(colors.border)
                .text_xs()
                .text_color(color)
                .child(crate::t!("sidebar.submodule_uninitialized").to_string()),
        );
    }
    if meta.conflicted {
        let color = if selected_or_active {
            colors.accent_foreground
        } else {
            colors.danger
        };
        row = row.child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_0p5()
                .text_xs()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(color)
                .child("!")
                .child(crate::t!("sidebar.submodule_conflicted").to_string()),
        );
    } else if meta.dirty {
        let color = if selected_or_active {
            colors.accent_foreground
        } else {
            colors.warning
        };
        row = row.child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_0p5()
                .text_xs()
                .text_color(color)
                .child(Icon::new(AssetIconName::FilePenLine).size_3())
                .child(crate::t!("sidebar.submodule_uncommitted").to_string()),
        );
    }
    Some(row.into_any_element())
}

pub(super) fn entry_hover_tooltip(
    compact: bool,
    is_folder: bool,
    explicit_tooltip: Option<SharedString>,
    accessibility_label: SharedString,
) -> Option<SharedString> {
    if compact && !is_folder {
        Some(accessibility_label)
    } else if let Some(tooltip) = explicit_tooltip {
        Some(tooltip)
    } else if !accessibility_label.is_empty() {
        Some(accessibility_label)
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_entry<V: Render>(
    entry: SidebarEntry,
    element_id: ElementId,
    selected: bool,
    compact: bool,
    search_query: &str,
    search_options: githunk_git_core::SearchOptions,
    visibility: &HistoryVisibility,
    tab: Entity<RepoTab>,
    host: SidebarHost,
    on_select: SelectSidebarEntry,
    owner: WeakEntity<SidebarView>,
    context_menu_entry: Option<ElementId>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> gpui_kit::AnyElement {
    let colors = cx.theme().colors;
    let row_group: SharedString = format!("sidebar-row:{element_id:?}").into();
    let menu_open = context_menu_entry.as_ref() == Some(&entry.id);
    let visibility_state = entry_visibility_state(&entry, visibility);
    let selection_id = entry.id.clone();
    let group = entry.group;
    let action = entry.action.clone();
    let folder = entry.folder.clone();
    let is_remote_host = entry.remote_host.is_some();
    let search_active = !search_query.is_empty();
    let expanded = folder
        .as_ref()
        .is_some_and(|folder| search_active || !tab.read(cx).is_sidebar_folder_collapsed(folder));
    let depth = entry.depth;
    let suffix = entry.suffix.clone();
    let accessibility_label = if folder.is_some() {
        let action = if expanded {
            crate::t!("sidebar.collapse_group")
        } else {
            crate::t!("sidebar.expand_group")
        };
        crate::t!(
            "sidebar.group_action",
            action = action,
            title = entry.accessibility_label()
        )
        .to_string()
    } else {
        entry.accessibility_label().to_string()
    };
    let accessibility_label = if entry.target.is_some() {
        crate::t!("sidebar_menu.context_action", name = accessibility_label).to_string()
    } else {
        accessibility_label
    };
    let click_tab = tab.clone();
    let click_target = entry.target.clone();
    let click_host = host.clone();
    let checkout_action = entry.checkout_action();
    let switch_worktree_path = entry.switch_worktree_action();
    let checkout_owner = owner.clone();
    let worktree_owner = owner.clone();
    let button = Button::new(element_id.clone())
        .ghost()
        .focus_ring(false)
        .w_full()
        .h(rems(ROW_HEIGHT))
        .border_1()
        .border_color(cx.theme().transparent)
        .focus_visible(|this| this.border_color(colors.ring))
        .when(compact, |this| this.p_2().gap_0())
        .when(!compact, |this| {
            this.pl(rems(entry_left_padding_rems(depth, folder.is_some())))
                .pr_1p5()
                .py_0()
        })
        .text_color(colors.foreground)
        .when(selected || entry.active, |this| {
            this.bg(colors.accent).text_color(colors.accent_foreground)
        })
        .when(
            !selected && !entry.active && visibility_state == EntryVisibilityState::Hidden,
            |this| this.text_color(colors.muted_foreground),
        )
        .accessibility_label(accessibility_label.clone())
        .when_some(folder.clone(), |this, _| this.aria_expanded(expanded))
        .when_some(
            entry_hover_tooltip(
                compact,
                folder.is_some(),
                entry.tooltip.clone(),
                accessibility_label.into(),
            ),
            |this, tooltip| this.tooltip(tooltip),
        )
        .on_click(move |event, window, cx| {
            if event.click_count() == 2
                && let Some(action) = checkout_action.clone()
            {
                let worktree = click_tab.read(cx).active_worktree.clone();
                let checkout_tab = click_tab.clone();
                (click_host.on_run_git_action)(checkout_tab, action, worktree, window, cx);
                checkout_owner
                    .update(cx, |view, cx| {
                        if view.rail_group.is_some() {
                            view.rail_group = None;
                            view.sync_cache_visibility(cx);
                            cx.notify();
                        }
                    })
                    .ok();
                return;
            }
            if event.click_count() == 2
                && let Some(path) = switch_worktree_path.clone()
            {
                let tab_id = click_tab.read(cx).id;
                (click_host.on_switch_worktree)(tab_id, path, cx);
                worktree_owner
                    .update(cx, |view, cx| {
                        if view.rail_group.is_some() {
                            view.rail_group = None;
                            view.sync_cache_visibility(cx);
                            cx.notify();
                        }
                    })
                    .ok();
                return;
            }
            if matches!(&action, EntryAction::OpenSubmodule { .. }) && event.click_count() != 2 {
                return;
            }
            match &action {
                EntryAction::Select => {
                    on_select(selection_id.clone(), cx);
                    // Branches, tags and stashes are commits in the graph, so
                    // the click jumps to the commit behind the row.
                    let jump = click_target.as_ref().and_then(|target| {
                        let tab = click_tab.read(cx);
                        let snapshot = tab.snapshot.as_ref()?;
                        let oid = match target {
                            SidebarTarget::Branch(name) | SidebarTarget::Tag(name) => {
                                snapshot.ref_tip(name)?
                            }
                            SidebarTarget::Stash(reference) => snapshot.stash_tip(reference)?,
                            _ => return None,
                        };
                        let searched_branch = search_active
                            .then(|| match target {
                                SidebarTarget::Branch(name) if group == SidebarGroup::Local => {
                                    Some(VisibilityTarget::LocalBranch(name.clone()))
                                }
                                SidebarTarget::Branch(name) if group == SidebarGroup::Remote => {
                                    Some(VisibilityTarget::RemoteBranch(name.clone()))
                                }
                                _ => None,
                            })
                            .flatten();
                        Some((tab.id, oid, searched_branch))
                    });
                    if let Some((tab_id, oid, searched_branch)) = jump {
                        let modifiers = event.modifiers();
                        if modifiers.secondary(cx) || modifiers.control {
                            (click_host.on_toggle_commit)(tab_id, oid, window, cx);
                        } else if let Some(target) = searched_branch {
                            (click_host.on_reveal_searched_branch)(tab_id, oid, target, cx);
                        } else {
                            (click_host.on_reveal_commit)(tab_id, oid, cx);
                        }
                    }
                }
                EntryAction::Inert => {}
                EntryAction::ToggleFolder(folder) => {
                    let folder = folder.clone();
                    click_tab.update(cx, |tab, cx| {
                        tab.toggle_sidebar_folder(folder);
                        cx.notify();
                    });
                    (click_host.on_notify)(cx);
                }
                EntryAction::OpenSubmodule {
                    work_dir,
                    relative,
                    initialized,
                } => {
                    if *initialized && let Some(path) = submodule_path(work_dir, relative) {
                        let tab_id = click_tab.read(cx).id;
                        (click_host.on_enter_submodule)(tab_id, path, cx);
                    }
                }
            }
        })
        .when(folder.is_some() || is_remote_host, |this| {
            let leading_icon = if is_remote_host {
                Icon::new(AssetIconName::Globe)
                    .size_3()
                    .flex_none()
                    .text_color(colors.muted_foreground)
            } else {
                Icon::new(if expanded {
                    AssetIconName::FolderOpen
                } else {
                    AssetIconName::Folder
                })
                .size_3()
                .flex_none()
                .text_color(colors.muted_foreground)
            };
            if compact || folder.is_none() {
                this.child(leading_icon)
            } else {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_none()
                        .gap_1()
                        .child(
                            Icon::new(if expanded {
                                AssetIconName::ChevronDown
                            } else {
                                AssetIconName::ChevronRight
                            })
                            .size_3()
                            .flex_none()
                            .text_color(colors.muted_foreground),
                        )
                        .child(leading_icon),
                )
            }
        })
        .when(folder.is_none() && !is_remote_host, |this| {
            this.child(entry_leading_icon(
                group,
                entry.worktree_meta,
                selected || entry.active,
                colors,
            ))
        })
        .when(!compact, |this| {
            let selected_or_active = selected || entry.active;
            let entry_search = entry.search_text();
            let full_search_text = (!search_query.is_empty()
                && entry_search != entry.label.as_ref())
            .then_some(entry_search);
            let label = highlighted_sidebar_text(
                &entry.label,
                full_search_text,
                folder.is_some(),
                search_query,
                search_options,
                selected_or_active,
                colors,
            );
            this.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_start(cx)
                    .child(div().w_full().truncate().child(label)),
            )
        })
        .when(
            !compact && visibility_state != EntryVisibilityState::Normal,
            |this| {
                let (icon_name, icon_color) = match visibility_state {
                    EntryVisibilityState::Soloed => (AssetIconName::Eye, colors.success),
                    EntryVisibilityState::Hidden => {
                        (AssetIconName::EyeOff, colors.muted_foreground)
                    }
                    EntryVisibilityState::Normal => unreachable!(),
                };
                this.child(
                    Icon::new(icon_name)
                        .size_3()
                        .flex_none()
                        .text_color(icon_color),
                )
            },
        )
        .when(!compact, |this| {
            let selected_or_active = selected || entry.active;
            let indicators = entry
                .worktree_meta
                .and_then(|meta| render_worktree_indicators(meta, selected_or_active, colors))
                .or_else(|| {
                    entry.submodule_meta.and_then(|meta| {
                        render_submodule_indicators(meta, selected_or_active, colors)
                    })
                });
            this.when_some(indicators, |this, indicators| this.child(indicators))
                .when_some(suffix, |this, suffix| {
                    let suffix_el = highlighted_sidebar_text(
                        &suffix,
                        None,
                        false,
                        search_query,
                        search_options,
                        selected_or_active,
                        colors,
                    );
                    this.child(
                        div()
                            .flex_none()
                            .h_full()
                            .flex()
                            .items_center()
                            .text_color(colors.muted_foreground)
                            .child(suffix_el),
                    )
                })
        });
    let Some(target) = entry.target.clone() else {
        return button.into_any_element();
    };
    let entry_id = entry.id.clone();
    let ui_state = window.use_keyed_state(
        namespaced_id(&element_id, "sidebar-entry-ui"),
        cx,
        |_, cx| {
            let focus = cx.new(|cx| SidebarEntryFocus(cx.focus_handle()));
            SidebarEntryUiState {
                focus: focus.read(cx).0.clone(),
                menu: None,
                menu_at: point(px(0.), px(0.)),
                epoch: 0,
                bounds: Rc::new(Cell::new(Bounds::default())),
                deferred: None,
                subscription: None,
            }
        },
    );
    let focus = ui_state.read(cx).focus.clone();
    let open = context_menu_entry.as_ref() == Some(&entry_id);
    // The keyboard path has no pointer to anchor to, so the row records where
    // it was painted and the menu opens against that box instead.
    let row_bounds = ui_state.read(cx).bounds.clone();
    let bounds_slot = row_bounds.clone();
    let button = button.child(
        canvas(move |bounds, _, _| bounds_slot.set(bounds), |_, _, _, _| {})
            .absolute()
            .size_full()
            .top_0()
            .left_0(),
    );
    let keyboard_owner = owner.clone();
    let keyboard_entry = entry_id.clone();
    let keyboard_state = ui_state.clone();
    let keyboard_target = menu_target_for(&tab, &host, target.clone());
    let pointer_owner = owner.clone();
    let pointer_entry = entry_id.clone();
    let pointer_state = ui_state.clone();
    let pointer_target = menu_target_for(&tab, &host, target.clone());
    let button = button
        .track_focus(&focus)
        .group(row_group.clone())
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            // A context-menu press always (re)opens the menu at the pointer,
            // even when this row's menu is already the open one.
            cx.stop_propagation();
            window.prevent_default();
            let Some(owner) = pointer_owner.upgrade() else {
                return;
            };
            open_sidebar_context_menu(
                owner,
                pointer_entry.clone(),
                pointer_state.clone(),
                pointer_target.clone(),
                event.position,
                window,
                cx,
            );
        })
        .on_key_down(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            let menu_key = (key == "f10" && event.keystroke.modifiers.shift)
                || key == "menu"
                || key == "contextmenu";
            if !menu_key {
                return;
            }
            let Some(owner) = keyboard_owner.upgrade() else {
                return;
            };
            let is_open = owner.read(cx).context_menu_entry.as_ref() == Some(&keyboard_entry);
            cx.stop_propagation();
            window.prevent_default();
            if is_open {
                owner.update(cx, |view, cx| {
                    view.context_menu_entry = None;
                    cx.notify();
                });
                return;
            }
            let row = keyboard_state.read(cx).bounds.get();
            open_sidebar_context_menu(
                owner,
                keyboard_entry.clone(),
                keyboard_state.clone(),
                keyboard_target.clone(),
                row.bottom_left(),
                window,
                cx,
            );
        });
    let more_label = crate::t!("sidebar.more_actions").to_string();
    let menu_button_target = menu_target_for(&tab, &host, target.clone());
    let menu_button_owner = owner.clone();
    let menu_button_entry = entry_id.clone();
    let menu_button_state = ui_state.clone();
    let menu_button = Button::new(namespaced_id(&element_id, "sidebar-entry-menu"))
        .icon(Icon::new(AssetIconName::EllipsisVertical))
        .small()
        .ghost()
        .p_0()
        .focus_ring(false)
        .flex_none()
        .opacity(if menu_open { 1. } else { 0. })
        .group_hover(row_group, |this| this.opacity(1.))
        .focus_visible(|this| this.opacity(1.))
        .accessibility_label(more_label.clone())
        .tooltip(more_label)
        .on_click(move |event, window, cx| {
            cx.stop_propagation();
            let Some(owner) = menu_button_owner.upgrade() else {
                return;
            };
            let is_open = owner.read(cx).context_menu_entry.as_ref() == Some(&menu_button_entry);
            if is_open {
                owner.update(cx, |view, cx| {
                    view.context_menu_entry = None;
                    cx.notify();
                });
                return;
            }
            open_sidebar_context_menu(
                owner,
                menu_button_entry.clone(),
                menu_button_state.clone(),
                menu_button_target.clone(),
                event.position(),
                window,
                cx,
            );
        });
    let button = button.when(!compact, |this| this.child(menu_button));
    let menu = ui_state.read(cx).menu.clone();
    let menu_at = ui_state.read(cx).menu_at;
    if open && let Some(menu) = menu {
        // The menu is drawn as a deferred layer anchored in window space, so
        // the list's clipping and scrolling cannot cut it off, and a press
        // anywhere else reaches the menu's own dismiss handling.
        return button
            .child(
                deferred(
                    anchored()
                        .position(menu_at)
                        .offset(point(px(2.), px(2.)))
                        .snap_to_window_with_margin(px(8.))
                        .anchor(Anchor::TopLeft)
                        .child(menu),
                )
                .with_priority(gpui_kit::base::POPUP_PRIORITY),
            )
            .into_any_element();
    }
    button.into_any_element()
}

pub(super) struct SidebarEntryFocus(FocusHandle);

impl Focusable for SidebarEntryFocus {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.0.clone()
    }
}

/// Per-row menu state. The menu lives here rather than inside a `Popover` so
/// that `SidebarView::context_menu_entry` is the only thing that decides
/// whether a menu is open.
pub(super) struct SidebarEntryUiState {
    pub(super) focus: FocusHandle,
    pub(super) menu: Option<Entity<PopupMenu>>,
    /// Where the menu's top-left corner goes, in window coordinates.
    pub(super) menu_at: gpui_kit::Point<Pixels>,
    /// Bumped on every open, so a dismissal left over from a replaced menu
    /// cannot close the one that replaced it.
    pub(super) epoch: u64,
    /// The row's painted bounds, the anchor for a keyboard-opened menu.
    pub(super) bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Held while open so anything that steps aside for popups, such as an
    /// enclosing flyout, knows this menu is up.
    pub(super) deferred: Option<gpui_kit::base::DeferredPopover>,
    pub(super) subscription: Option<Subscription>,
}

pub(crate) fn render_collapsed(
    sidebar_view: &Entity<SidebarView>,
    tab: Option<Entity<RepoTab>>,
    host: SidebarHost,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let Some(tab) = tab else {
        return div().into_any_element();
    };
    let view = sidebar_view.read(cx);
    let Some(key) = view.key.clone() else {
        return div().into_any_element();
    };
    let groups = view.cache.groups.clone();
    let rail_group = view.rail_group;
    let colors = cx.theme().colors;
    let view_entity = sidebar_view.clone();

    let rem_size = window.rem_size();
    // Keep rail flyouts inside the workspace band: below the command toolbar
    // and above the status bar, using Popover's native `boundary` clamp.
    let workspace_top = px(34.) + rems(2.25).to_pixels(rem_size);
    let statusbar_height = rems(1.75).to_pixels(rem_size);
    let flyout_margin = px(8.);
    let workspace_bounds = Bounds {
        origin: point(flyout_margin, workspace_top),
        size: gpui_kit::size(
            window.viewport_size().width - flyout_margin * 2.,
            window.viewport_size().height - workspace_top - statusbar_height,
        ),
    };

    let rail = div()
        .debug_selector(|| "workspace-sidebar-collapsed".into())
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .p_1()
        .gap_1()
        .bg(colors.sidebar)
        .border_r_1()
        .border_color(colors.border);
    let mut rail_groups = div().flex().flex_col().flex_1().min_h_0().gap_1();
    let actions = SidebarActions {
        tab: tab.clone(),
        host: host.clone(),
        on_select: Rc::new({
            let view = view_entity.clone();
            move |id, cx: &mut App| {
                view.update(cx, |view, cx| view.cache.select(id, cx));
            }
        }),
        compact: true,
    };
    for group in GROUPS {
        let index = group.index();
        let cached = &groups[index];
        let open = rail_group == Some(group);
        let search_active = !key.search_query(group).trim().is_empty();
        let count = if search_active {
            cached.filtered_leaf_count
        } else {
            cached.leaf_count
        };
        let header = render_header(
            header_id(key.tab_id, group),
            group,
            count,
            !open,
            actions.clone(),
            None,
            cx,
        );
        let header = if (search_active && cached.visible_indices.is_empty())
            || cached.leaf_count == 0
        {
            header.into_any_element()
        } else {
            let flyout_view = view_entity.clone();
            let flyout_tab = tab.clone();
            let flyout_host = host.clone();

            let open_owner = view_entity.clone();
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_none()
                .min_h_0()
                .min_w_0()
                .debug_selector(|| header_selector(group).to_string())
                .child(
                    Popover::new(ElementId::Name(
                        format!("sidebar-group-flyout-{}-{group:?}", key.tab_id).into(),
                    ))
                    .anchor(Anchor::LeftCenter)
                    .offset(px(6.))
                    .boundary(workspace_bounds)
                    .open(open)
                    .trigger(header)
                    .trigger_style(StyleRefinement::default().w_full().flex_shrink_0())
                    .on_open_change(move |open, _, cx| {
                        let open = *open;
                        open_owner.update(cx, |view, cx| {
                            if open {
                                view.rail_group = Some(group);
                            } else if view.rail_group == Some(group) {
                                view.rail_group = None;
                                // Its rows leave the tree with the flyout, so any
                                // menu they were showing goes with them.
                                view.context_menu_entry = None;
                            } else {
                                return;
                            }
                            view.sync_cache_visibility(cx);
                            cx.notify();
                        });
                    })
                    .content(move |_, window, cx| {
                        let rem_size = window.rem_size();
                        let (
                            flyout_key,
                            entries,
                            visible_indices,
                            visible_sizes,
                            flyout_count,
                            scroll_handle,
                            selected_id,
                            context_menu_entry,
                        ) = {
                            let view = flyout_view.read(cx);
                            let cached = &view.cache.groups[group.index()];
                            let flyout_key = view.key.clone().expect("sidebar key");
                            let flyout_count = if flyout_key.search_query(group).trim().is_empty() {
                                cached.leaf_count
                            } else {
                                cached.filtered_leaf_count
                            };
                            (
                                flyout_key,
                                cached.entries.clone(),
                                cached.visible_indices.clone(),
                                cached.visible_sizes.clone(),
                                flyout_count,
                                cached.scroll_handle.clone(),
                                view.cache.selected_id.clone(),
                                view.context_menu_entry.clone(),
                            )
                        };
                        // Pin the surface to the full workspace band so the
                        // flyout does not shrink for small groups. The popover
                        // surface pads 0.75rem per side, so the body takes the
                        // rest and the list absorbs whatever is left over.
                        let flyout_height = (workspace_bounds.size.height
                            - rems(1.5).to_pixels(rem_size))
                        .max(rems(ROW_HEIGHT).to_pixels(rem_size));
                        let select_view = flyout_view.clone();
                        let flyout_actions = SidebarActions {
                            tab: flyout_tab.clone(),
                            host: flyout_host.clone(),
                            on_select: Rc::new(move |id, cx: &mut App| {
                                select_view.update(cx, |view, cx| view.select_entry(id, true, cx));
                            }),
                            compact: false,
                        };
                        div()
                            .debug_selector(|| "workspace-sidebar-group-flyout".into())
                            .w(rems(18.).to_pixels(rem_size))
                            .h(flyout_height)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(cx.theme().colors.foreground)
                                            .child(group.title()),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_color(cx.theme().colors.muted_foreground)
                                            .child(flyout_count.to_string()),
                                    ),
                            )
                            .child(render_entries(
                                &flyout_key,
                                group,
                                entries,
                                visible_indices,
                                visible_sizes,
                                scroll_handle,
                                selected_id,
                                flyout_actions,
                                flyout_view.clone(),
                                context_menu_entry,
                                SidebarScope::Rail,
                                cx,
                            ))
                    }),
                )
                .into_any_element()
        };
        rail_groups = rail_groups.child(header);
    }
    rail.child(rail_groups).into_any_element()
}

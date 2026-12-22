pub use entry::render_collapsed;
mod header;
pub(super) use header::*;
mod entry;
pub(super) use entry::SidebarEntryUiState;
use entry::*;

use gpui_kit::component::input::{
    InputGroup, InputGroupAddon, InputGroupAddonAlignment, InputGroupButton,
};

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
    let search_error = cached.search_error.clone();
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
            SidebarPanelHeaderCtx {
                id: header_id(data.key.tab_id, group),
                group,
                count: match_count,
                actions: actions.clone(),
                owner: view_entity.clone(),
                context_menu_entry: data.context_menu_entry.clone(),
            },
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
                    SidebarEntriesRenderCtx {
                        key: data.key,
                        group: target_group,
                        entries: group_cache.entries.clone(),
                        visible_indices: group_cache.visible_indices.clone(),
                        sizes: group_cache.visible_sizes.clone(),
                        scroll_handle: group_cache.scroll_handle.clone(),
                        selected_id: data.selected_id.clone(),
                        actions: actions.clone(),
                        owner: view_entity.clone(),
                        context_menu_entry: data.context_menu_entry.clone(),
                        compiled_search: group_cache.compiled_search.clone(),
                        scope: SidebarScope::Inline,
                    },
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
                .py_1p5()
                .px_2()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .debug_selector(|| "sidebar-search-control".into())
                        .key_context("SidebarSearch")
                        .on_action(move |_: &crate::actions::ClearSidebarSearch, window, cx| {
                            on_clear_search(window, cx);
                        })
                        .when_some(search_input, |this, search_input| {
                            let aria_label = match group {
                                SidebarGroup::Local | SidebarGroup::Remote => {
                                    crate::t!("sidebar.search_placeholder_branches").to_string()
                                }
                                SidebarGroup::Tags => {
                                    crate::t!("sidebar.search_placeholder_tags").to_string()
                                }
                                SidebarGroup::Stashes => {
                                    crate::t!("sidebar.search_placeholder_stashes").to_string()
                                }
                                SidebarGroup::Worktrees => {
                                    crate::t!("sidebar.search_placeholder_worktrees").to_string()
                                }
                                SidebarGroup::Submodules => {
                                    crate::t!("sidebar.search_placeholder_submodules").to_string()
                                }
                            };
                            this.child(
                                InputGroup::new("sidebar-search-group")
                                    .invalid(has_error)
                                    .addon(
                                        InputGroupAddon::new("sidebar-search-icon")
                                            .align(InputGroupAddonAlignment::InlineStart)
                                            .child(
                                                Icon::new(AssetIconName::Search)
                                                    .size_3p5()
                                                    .text_color(colors.muted_foreground),
                                            ),
                                    )
                                    .input(
                                        Input::new(search_input)
                                            .id("sidebar-search-input")
                                            .aria_label(aria_label)
                                            .cleanable(true),
                                    )
                                    .addon(
                                        InputGroupAddon::new("sidebar-search-options")
                                            .align(InputGroupAddonAlignment::InlineEnd)
                                            .gap_0p5()
                                            .when(search_active, |addon| {
                                                addon.child(
                                                    div()
                                                        .debug_selector(|| {
                                                            "sidebar-search-count".into()
                                                        })
                                                        .px_1()
                                                        .text_xs()
                                                        .text_color(if has_error {
                                                            colors.danger
                                                        } else {
                                                            colors.muted_foreground
                                                        })
                                                        .whitespace_nowrap()
                                                        .child(match_count.to_string()),
                                                )
                                            })
                                            .child(
                                                InputGroupButton::new("sidebar-search-case")
                                                    .label("Aa")
                                                    .px_1p5()
                                                    .when(search_options.case_sensitive, |b| {
                                                        b.secondary()
                                                    })
                                                    .when(!search_options.case_sensitive, |b| {
                                                        b.ghost()
                                                    })
                                                    .selected(search_options.case_sensitive)
                                                    .tooltip(
                                                        crate::t!("diff.search_match_case")
                                                            .to_string(),
                                                    )
                                                    .debug_selector(|| "sidebar-search-case".into())
                                                    .on_click(move |_, _, cx| {
                                                        let mut next = search_options;
                                                        next.case_sensitive = !next.case_sensitive;
                                                        on_toggle_case(next, cx);
                                                    }),
                                            )
                                            .child(
                                                InputGroupButton::new("sidebar-search-word")
                                                    .label("ab")
                                                    .px_1p5()
                                                    .when(search_options.whole_word, |b| {
                                                        b.secondary()
                                                    })
                                                    .when(!search_options.whole_word, |b| b.ghost())
                                                    .selected(search_options.whole_word)
                                                    .tooltip(
                                                        crate::t!("diff.search_whole_word")
                                                            .to_string(),
                                                    )
                                                    .debug_selector(|| "sidebar-search-word".into())
                                                    .on_click(move |_, _, cx| {
                                                        let mut next = search_options;
                                                        next.whole_word = !next.whole_word;
                                                        on_toggle_word(next, cx);
                                                    }),
                                            )
                                            .child(
                                                InputGroupButton::new("sidebar-search-regex")
                                                    .label(".*")
                                                    .px_1p5()
                                                    .when(search_options.regex, |b| b.secondary())
                                                    .when(!search_options.regex, |b| b.ghost())
                                                    .selected(search_options.regex)
                                                    .tooltip(regex_tooltip)
                                                    .debug_selector(|| {
                                                        "sidebar-search-regex".into()
                                                    })
                                                    .on_click(move |_, _, cx| {
                                                        let mut next = search_options;
                                                        next.regex = !next.regex;
                                                        on_toggle_regex(next, cx);
                                                    }),
                                            ),
                                    ),
                            )
                        }),
                )
        })
        .child(body)
        .into_any_element()
}

pub(super) struct SidebarEntriesRenderCtx<'a> {
    pub(super) key: &'a SidebarKey,
    pub(super) group: SidebarGroup,
    pub(super) entries: Rc<Vec<SidebarEntry>>,
    pub(super) visible_indices: Rc<Vec<usize>>,
    pub(super) sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    pub(super) scroll_handle: VirtualListScrollHandle,
    pub(super) selected_id: Option<ElementId>,
    pub(super) actions: SidebarActions,
    pub(super) owner: Entity<SidebarView>,
    pub(super) context_menu_entry: Option<ElementId>,
    pub(super) compiled_search: Option<Rc<githunk_core::CompiledSearchQuery>>,
    pub(super) scope: SidebarScope,
}

pub(super) fn render_entries<V: Render>(
    ctx: SidebarEntriesRenderCtx<'_>,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let SidebarEntriesRenderCtx {
        key,
        group,
        entries,
        visible_indices,
        sizes,
        scroll_handle,
        selected_id,
        actions,
        owner,
        context_menu_entry,
        compiled_search,
        scope,
    } = ctx;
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
                                        SidebarEntryRenderCtx {
                                            entry: entry.clone(),
                                            element_id: scope.id(entry.id.clone()),
                                            selected: selected_id.as_ref() == Some(&entry.id),
                                            compact,
                                            search_query: search_query.as_ref(),
                                            search_options,
                                            compiled_search: compiled_search.as_deref(),
                                            visibility: &visibility,
                                            tab: tab.clone(),
                                            host: host.clone(),
                                            on_select: on_select.clone(),
                                            owner: owner.downgrade(),
                                            context_menu_entry: context_menu_entry.clone(),
                                        },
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
        if crate::ui::remote_dialog::is_invalid_remote_url(&url) {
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
                                                            let display = cx
                                                                .background_executor()
                                                                .spawn(async move {
                                                                    #[cfg(not(
                                                                        target_family = "wasm"
                                                                    ))]
                                                                    let canonical_root =
                                                                        std::fs::canonicalize(
                                                                            &repo_root,
                                                                        )
                                                                        .unwrap_or_else(|_| {
                                                                            repo_root.clone()
                                                                        });
                                                                    #[cfg(target_family = "wasm")]
                                                                    let canonical_root =
                                                                        repo_root.clone();
                                                                    #[cfg(not(
                                                                        target_family = "wasm"
                                                                    ))]
                                                                    let canonical_chosen =
                                                                        std::fs::canonicalize(
                                                                            &chosen,
                                                                        )
                                                                        .unwrap_or_else(|_| {
                                                                            chosen.clone()
                                                                        });
                                                                    #[cfg(target_family = "wasm")]
                                                                    let canonical_chosen =
                                                                        chosen.clone();
                                                                    canonical_chosen
                                                                        .strip_prefix(
                                                                            &canonical_root,
                                                                        )
                                                                        .unwrap_or(&chosen)
                                                                        .to_string_lossy()
                                                                        .into_owned()
                                                                })
                                                                .await;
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

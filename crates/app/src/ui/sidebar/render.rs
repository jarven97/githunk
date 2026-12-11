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
    app_weak: WeakEntity<GitHunk>,
    data: SidebarRenderData<'_>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> gpui_kit::AnyElement {
    let colors = cx.theme().colors;
    let search_query = data.key.search_query.trim();
    let search_active = !search_query.is_empty();
    let total_matches: usize = data
        .groups
        .iter()
        .map(|group| group.filtered_leaf_count)
        .sum();
    let app_for_clear = app_weak.clone();
    let search_input = data.search_input;
    let selection_view = view_entity.clone();
    let tab_loading = {
        let tab = tab_entity.read(cx);
        tab.loading && tab.snapshot.is_none()
    };
    let body = if tab_loading {
        sidebar_skeleton()
    } else {
        render_groups(
            view_entity,
            tab_entity,
            app_weak,
            Rc::new(move |id, cx: &mut App| {
                selection_view.update(cx, |view, cx| {
                    view.select_entry(id, false, cx);
                });
            }),
            data,
            SidebarScope::Inline,
            window,
            cx,
        )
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
        .child(
            div()
                .flex_shrink_0()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .py_2()
                .px_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(|| "sidebar-search-control".into())
                        .key_context("SidebarSearch")
                        .on_action(move |_: &crate::actions::ClearSidebarSearch, window, cx| {
                            app_for_clear
                                .update(cx, |app, cx| app.clear_sidebar_search(window, cx))
                                .ok();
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
                                    .small()
                                    .w_full()
                                    .when(search_active, |input| {
                                        input.suffix(
                                            div()
                                                .debug_selector(|| "sidebar-search-count".into())
                                                .text_xs()
                                                .text_color(colors.muted_foreground)
                                                .whitespace_nowrap()
                                                .child(total_matches.to_string()),
                                        )
                                    }),
                            )
                        }),
                ),
        )
        .child(body)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_groups<V: Render>(
    owner: Entity<SidebarView>,
    tab: Entity<RepoTab>,
    app: WeakEntity<GitHunk>,
    on_select: SelectSidebarEntry,
    data: SidebarRenderData<'_>,
    scope: SidebarScope,
    window: &mut Window,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let key = data.key;
    let search_active = !key.search_query.trim().is_empty();
    let total_matches: usize = data
        .groups
        .iter()
        .map(|group| group.filtered_leaf_count)
        .sum();
    if search_active && total_matches == 0 {
        let colors = cx.theme().colors;
        return div()
            .id(scope.id(("sidebar-groups", key.tab_id).into()))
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
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(crate::t!("sidebar.search_no_results").to_string()),
            );
    }

    let actions = SidebarActions {
        tab: tab.clone(),
        app: app.clone(),
        on_select,
        compact: false,
    };
    let mut groups = div()
        .id(scope.id(("sidebar-groups", key.tab_id).into()))
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .p_1()
        .gap_1();
    let header_px = rems(HEADER_HEIGHT).to_pixels(window.rem_size());
    let row_px = rems(ROW_HEIGHT).to_pixels(window.rem_size());
    for group in GROUPS {
        let index = group.index();
        let cached = &data.groups[index];
        if search_active && cached.filtered_leaf_count == 0 {
            continue;
        }
        let collapsed = if search_active {
            false
        } else {
            key.collapsed_groups[index]
        };
        let count = if search_active {
            cached.filtered_leaf_count
        } else {
            cached.leaf_count
        };
        let mut section = div()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .debug_selector(|| header_selector(group).to_string())
            .child(render_expanded_header(
                scope.id(header_id(key.tab_id, group)),
                group,
                count,
                collapsed,
                actions.clone(),
                owner.clone(),
                data.context_menu_entry.clone(),
                window,
                cx,
            ));
        if !collapsed && !cached.visible_entries.is_empty() {
            let max_height = header_px + row_px * cached.visible_entries.len() as f32;
            section = section
                .child(render_entries(
                    key,
                    group,
                    cached.visible_entries.clone(),
                    cached.visible_sizes.clone(),
                    cached.scroll_handle.clone(),
                    data.selected_id.clone(),
                    actions.clone(),
                    owner.clone(),
                    data.context_menu_entry.clone(),
                    scope,
                    cx,
                ))
                .flex_1()
                .max_h(max_height);
        } else {
            section = section.flex_none();
        }
        groups = groups.child(section);
    }
    groups
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_entries<V: Render>(
    key: &SidebarKey,
    group: SidebarGroup,
    entries: Rc<Vec<SidebarEntry>>,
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
    let app = actions.app;
    let on_select = actions.on_select;
    let compact = actions.compact;
    let search_query = SharedString::from(key.search_query.trim().to_owned());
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
                    entries
                        .get(range)
                        .map(|entries| {
                            entries
                                .iter()
                                .map(|entry| {
                                    render_entry(
                                        entry.clone(),
                                        scope.id(entry.id.clone()),
                                        selected_id.as_ref() == Some(&entry.id),
                                        compact,
                                        search_query.as_ref(),
                                        &visibility,
                                        tab.clone(),
                                        app.clone(),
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

#[allow(clippy::too_many_arguments)]
pub(super) fn render_expanded_header<V: Render>(
    id: ElementId,
    group: SidebarGroup,
    count: usize,
    collapsed: bool,
    actions: SidebarActions,
    owner: Entity<SidebarView>,
    context_menu_entry: Option<ElementId>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> gpui_kit::AnyElement {
    let tab = actions.tab.clone();
    let app = actions.app.clone();
    let button = render_header(id.clone(), group, count, collapsed, actions, cx);
    if group != SidebarGroup::Remote {
        return button.into_any_element();
    }
    let header_group: SharedString = format!("sidebar-header:{id:?}").into();
    let entry_id = namespaced_id(&id, "sidebar-header-menu");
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
    let open = context_menu_entry.as_ref() == Some(&entry_id);
    let row_bounds = ui_state.read(cx).bounds.clone();
    let bounds_slot = row_bounds;
    let add_label = crate::t!("sidebar.add_remote").to_string();
    let add_app = app.clone();
    let add_tab = tab.clone();
    let add_button = Button::new(namespaced_id(&id, "add-remote"))
        .icon(Icon::new(AssetIconName::Plus))
        .xsmall()
        .ghost()
        .focus_ring(false)
        .flex_none()
        .opacity(if open { 1. } else { 0. })
        .group_hover(header_group.clone(), |this| this.opacity(1.))
        .focus_visible(|this| this.opacity(1.))
        .debug_selector(|| "sidebar-remote-add".into())
        .accessibility_label(add_label.clone())
        .tooltip(add_label)
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            let app = add_app.clone();
            let tab = add_tab.clone();
            crate::ui::remote_dialog::open_add_remote_dialog(
                &add_tab,
                Rc::new(move |name, fetch_url, push_url, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.add_remote(tab.clone(), name, fetch_url, push_url, cx);
                    });
                }),
                window,
                cx,
            );
        });
    let pointer_owner = owner.downgrade();
    let pointer_entry = entry_id.clone();
    let pointer_state = ui_state.clone();
    let pointer_target = menu_target_for(&tab, &app, SidebarTarget::RemoteGroup);
    let keyboard_owner = owner.downgrade();
    let keyboard_entry = entry_id.clone();
    let keyboard_state = ui_state.clone();
    let keyboard_target = menu_target_for(&tab, &app, SidebarTarget::RemoteGroup);
    let button = button
        .track_focus(&focus)
        .group(header_group)
        .child(
            canvas(move |bounds, _, _| bounds_slot.set(bounds), |_, _, _, _| {})
                .absolute()
                .size_full()
                .top_0()
                .left_0(),
        )
        .child(add_button)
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

#[allow(clippy::too_many_arguments)]
pub(super) fn render_header(
    id: ElementId,
    group: SidebarGroup,
    count: usize,
    collapsed: bool,
    actions: SidebarActions,
    cx: &App,
) -> Button {
    let compact = actions.compact;
    let tab = actions.tab;
    let app = actions.app;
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
        .xsmall()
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
                colors.foreground.opacity(0.85)
            } else {
                colors.muted_foreground
            };
            this.px_2()
                .py_0()
                .gap_1()
                .text_color(text_color)
                .when(expanded, |this| this.bg(colors.accent.opacity(0.35)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Icon::new(if expanded {
                                AssetIconName::ChevronDown
                            } else {
                                AssetIconName::ChevronRight
                            })
                            .size_3()
                            .flex_none()
                            .text_color(icon_color),
                        )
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
                                        .text_xs()
                                        .font_weight(if expanded {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .child(title),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .text_xs()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(colors.muted_foreground)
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
            app.update(cx, |_, cx| {
                tab.update(cx, |tab, cx| {
                    tab.toggle_sidebar_group(group);
                    cx.notify();
                });
                cx.notify();
            })
            .ok();
        })
}

pub(super) fn highlighted_sidebar_text(
    text: &SharedString,
    full_search_text: Option<&str>,
    is_folder: bool,
    query: &str,
    selected_or_active: bool,
    colors: ThemeColor,
) -> gpui_kit::AnyElement {
    let query = query.trim();
    if query.is_empty() || text.is_empty() {
        return text.clone().into_any_element();
    }

    let ranges = sidebar_highlight_ranges(text.as_ref(), full_search_text, is_folder, query);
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
    if !is_folder && let Some(ranges) = git_core::fuzzy_match_ranges(text, query) {
        return ranges;
    }

    if !is_folder
        && let Some(full) = full_search_text
        && let Some(prefix_len) = full.len().checked_sub(text.len())
        && full.is_char_boundary(prefix_len)
        && &full[prefix_len..] == text
        && let Some(full_ranges) = git_core::fuzzy_match_ranges(full, query)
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
        if let Some(ranges) = git_core::fuzzy_match_ranges(text, token) {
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
    let mut row = div()
        .flex_none()
        .h_full()
        .flex()
        .items_center()
        .gap_1p5()
        .text_xs();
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

#[allow(clippy::too_many_arguments)]
pub(super) fn render_entry<V: Render>(
    entry: SidebarEntry,
    element_id: ElementId,
    selected: bool,
    compact: bool,
    search_query: &str,
    visibility: &HistoryVisibility,
    tab: Entity<RepoTab>,
    app: WeakEntity<GitHunk>,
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
            title = entry.accessibility_label
        )
        .to_string()
    } else {
        entry.accessibility_label.to_string()
    };
    let accessibility_label = if entry.target.is_some() {
        crate::t!("sidebar_menu.context_action", name = accessibility_label).to_string()
    } else {
        accessibility_label
    };
    let click_tab = tab.clone();
    let click_target = entry.target.clone();
    let click_app = app.clone();
    let checkout_action = entry.checkout_action();
    let switch_worktree_path = entry.switch_worktree_action();
    let checkout_owner = owner.clone();
    let worktree_owner = owner.clone();
    let button = Button::new(element_id.clone())
        .ghost()
        .xsmall()
        .focus_ring(false)
        .w_full()
        .h(rems(ROW_HEIGHT))
        .border_1()
        .border_color(cx.theme().transparent)
        .focus_visible(|this| this.border_color(colors.ring))
        .when(compact, |this| this.p_2().gap_0())
        .when(!compact, |this| {
            this.pl(rems(entry_left_padding_rems(depth, folder.is_some())))
                .pr_2()
                .py_0()
        })
        .text_xs()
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
        .map(|this| {
            if compact && folder.is_none() {
                this.tooltip(accessibility_label)
            } else if let Some(tooltip) = entry.tooltip.clone() {
                this.tooltip(tooltip)
            } else {
                this
            }
        })
        .on_click(move |event, window, cx| {
            if event.click_count() == 2
                && let Some(action) = checkout_action.clone()
            {
                let worktree = click_tab.read(cx).active_worktree.clone();
                let checkout_tab = click_tab.clone();
                click_app
                    .update(cx, move |app, cx| {
                        app.run_sidebar_git_action(checkout_tab, action, worktree, window, cx);
                    })
                    .ok();
                checkout_owner
                    .update(cx, |view, cx| {
                        if view.rail_group.is_some() {
                            view.rail_group = None;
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
                click_app
                    .update(cx, |app, cx| app.switch_worktree(tab_id, path, cx))
                    .ok();
                worktree_owner
                    .update(cx, |view, cx| {
                        if view.rail_group.is_some() {
                            view.rail_group = None;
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
                        Some((tab.id, oid))
                    });
                    if let Some((tab_id, oid)) = jump {
                        click_app
                            .update(cx, |app, cx| app.reveal_sidebar_commit(tab_id, oid, cx))
                            .ok();
                    }
                }
                EntryAction::Inert => {}
                EntryAction::ToggleFolder(folder) => {
                    let folder = folder.clone();
                    click_app
                        .update(cx, |_, cx| {
                            click_tab.update(cx, |tab, cx| {
                                tab.toggle_sidebar_folder(folder);
                                cx.notify();
                            });
                            cx.notify();
                        })
                        .ok();
                }
                EntryAction::OpenSubmodule {
                    work_dir,
                    relative,
                    initialized,
                } => {
                    if *initialized && let Some(path) = submodule_path(work_dir, relative) {
                        let tab_id = click_tab.read(cx).id;
                        click_app
                            .update(cx, |app, cx| app.enter_submodule(tab_id, path, cx))
                            .ok();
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
            let full_search_text = (!search_query.is_empty() && entry.search_text != entry.label)
                .then_some(entry.search_text.as_ref());
            let label = highlighted_sidebar_text(
                &entry.label,
                full_search_text,
                folder.is_some(),
                search_query,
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
                .and_then(|meta| render_worktree_indicators(meta, selected_or_active, colors));
            this.when_some(indicators, |this, indicators| this.child(indicators))
                .when_some(suffix, |this, suffix| {
                    let suffix_el = highlighted_sidebar_text(
                        &suffix,
                        None,
                        false,
                        search_query,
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
    let keyboard_target = menu_target_for(&tab, &app, target.clone());
    let pointer_owner = owner.clone();
    let pointer_entry = entry_id.clone();
    let pointer_state = ui_state.clone();
    let pointer_target = menu_target_for(&tab, &app, target.clone());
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
    let menu_button_target = menu_target_for(&tab, &app, target.clone());
    let menu_button_owner = owner.clone();
    let menu_button_entry = entry_id.clone();
    let menu_button_state = ui_state.clone();
    let menu_button = Button::new(namespaced_id(&element_id, "sidebar-entry-menu"))
        .icon(Icon::new(AssetIconName::EllipsisVertical))
        .xsmall()
        .ghost()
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
    app: &mut GitHunk,
    window: &mut Window,
    cx: &mut Context<GitHunk>,
) -> impl IntoElement + use<> {
    let Some(tab) = app.active_tab() else {
        return div().into_any_element();
    };
    let view = sidebar_view.read(cx);
    let Some(key) = view.key.clone() else {
        return div().into_any_element();
    };
    let groups = view.cache.groups.clone();
    let rail_group = view.rail_group;
    let search_active = !key.search_query.trim().is_empty();
    let colors = cx.theme().colors;
    let app_weak = cx.weak_entity();
    let view_entity = sidebar_view.clone();

    let rem_size = window.rem_size();
    // Keep rail flyouts inside the workspace band: below the command toolbar
    // and above the status bar, using Popover's native `boundary` clamp.
    let workspace_top = px(34.) + rems(2.).to_pixels(rem_size);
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
        app: app_weak.clone(),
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
            cx,
        );
        let header = if (search_active && cached.visible_entries.is_empty())
            || cached.entries.is_empty()
        {
            header.into_any_element()
        } else {
            let flyout_view = view_entity.clone();
            let flyout_tab = tab.clone();
            let flyout_app = app_weak.clone();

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
                            cx.notify();
                        });
                    })
                    .content(move |_, window, cx| {
                        let rem_size = window.rem_size();
                        let (
                            flyout_key,
                            visible_entries,
                            visible_sizes,
                            flyout_count,
                            scroll_handle,
                            selected_id,
                            context_menu_entry,
                        ) = {
                            let view = flyout_view.read(cx);
                            let cached = &view.cache.groups[group.index()];
                            let flyout_key = view.key.clone().expect("sidebar key");
                            let flyout_count = if flyout_key.search_query.trim().is_empty() {
                                cached.leaf_count
                            } else {
                                cached.filtered_leaf_count
                            };
                            (
                                flyout_key,
                                cached.visible_entries.clone(),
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
                            app: flyout_app.clone(),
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
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(cx.theme().colors.foreground)
                                            .child(group.title()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().colors.muted_foreground)
                                            .child(flyout_count.to_string()),
                                    ),
                            )
                            .child(render_entries(
                                &flyout_key,
                                group,
                                visible_entries,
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

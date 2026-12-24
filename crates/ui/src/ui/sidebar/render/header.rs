use super::*;

pub(crate) struct SidebarPanelHeaderCtx {
    pub(crate) id: ElementId,
    pub(crate) group: SidebarGroup,
    pub(crate) count: usize,
    pub(crate) actions: SidebarActions,
    pub(crate) owner: Entity<SidebarView>,
    pub(crate) context_menu_entry: Option<ElementId>,
    pub(crate) on_close_popover: Option<SidebarWindowFn>,
}

fn branch_sort_order_label(order: BranchSortOrder) -> String {
    match order {
        BranchSortOrder::NameAsc => crate::t!("sidebar.branch_sort_name_asc").to_string(),
        BranchSortOrder::NameDesc => crate::t!("sidebar.branch_sort_name_desc").to_string(),
        BranchSortOrder::RecentFirst => crate::t!("sidebar.branch_sort_recent_first").to_string(),
        BranchSortOrder::OldestFirst => crate::t!("sidebar.branch_sort_oldest_first").to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_branches_panel_header(
    id: ElementId,
    tab_id: u64,
    count: usize,
    view_mode: BranchViewMode,
    sort_order: BranchSortOrder,
    host: &SidebarHost,
    on_close_popover: Option<SidebarWindowFn>,
    colors: ThemeColor,
) -> gpui_kit::AnyElement {
    let (view_icon, view_tooltip) = match view_mode {
        BranchViewMode::Tree => (
            AssetIconName::FolderTree,
            crate::t!("sidebar.branch_view_list").to_string(),
        ),
        BranchViewMode::List => (
            AssetIconName::List,
            crate::t!("sidebar.branch_view_tree").to_string(),
        ),
    };
    let on_set_view_mode = host.on_set_branch_view_mode.clone();
    let view_toggle = Button::new(("sidebar-branches-view-toggle", tab_id))
        .debug_selector(|| "sidebar-branches-view-toggle".into())
        .icon(Icon::new(view_icon))
        .small()
        .ghost()
        .p_0()
        .focus_ring(false)
        .flex_none()
        .accessibility_label(view_tooltip.clone())
        .tooltip(view_tooltip)
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            on_set_view_mode(view_mode.toggled(), cx);
        });

    let sort_icon = match sort_order {
        BranchSortOrder::NameDesc | BranchSortOrder::RecentFirst => {
            gpui_kit::component::IconName::SortDescending
        }
        BranchSortOrder::NameAsc | BranchSortOrder::OldestFirst => {
            gpui_kit::component::IconName::SortAscending
        }
    };
    let sort_tooltip = crate::t!("sidebar.branch_sort").to_string();
    let on_set_sort_order = host.on_set_branch_sort_order.clone();
    let sort_menu_button = Button::new(("sidebar-branches-sort-menu", tab_id))
        .debug_selector(|| "sidebar-branches-sort-menu".into())
        .icon(Icon::new(sort_icon))
        .small()
        .ghost()
        .p_0()
        .focus_ring(false)
        .flex_none()
        .accessibility_label(sort_tooltip.clone())
        .tooltip(sort_tooltip)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
            for option in BranchSortOrder::ALL {
                let on_select = on_set_sort_order.clone();
                menu = menu.item(
                    PopupMenuItem::new(branch_sort_order_label(option))
                        .checked(option == sort_order)
                        .on_click(move |_, _, cx| on_select(option, cx)),
                );
            }
            menu
        });

    div()
        .id(id)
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
                .child(count.to_string()),
        )
        .child(view_toggle)
        .child(sort_menu_button)
        .when_some(on_close_popover, |el, cb| {
            el.child(crate::ui::workspace_dock::popover_close_button(cb))
        })
        .into_any_element()
}

pub(crate) fn render_panel_header<V: Render>(
    ctx: SidebarPanelHeaderCtx,
    window: &mut Window,
    cx: &mut Context<V>,
) -> gpui_kit::AnyElement {
    let SidebarPanelHeaderCtx {
        id,
        group,
        count,
        actions,
        owner,
        context_menu_entry,
        on_close_popover,
    } = ctx;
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
        .when_some(add_button, |this, button| this.child(button))
        .when_some(on_close_popover, |this, cb| {
            this.child(crate::ui::workspace_dock::popover_close_button(cb))
        });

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

pub(crate) fn render_header(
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn highlighted_sidebar_text(
    text: &SharedString,
    full_search_text: Option<&str>,
    is_folder: bool,
    query: &str,
    options: githunk_core::SearchOptions,
    compiled_query: Option<&githunk_core::CompiledSearchQuery>,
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
        compiled_query
            .map(|compiled| compiled.find_ranges(text.as_ref()))
            .unwrap_or_default()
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

pub(crate) fn sidebar_highlight_ranges(
    text: &str,
    full_search_text: Option<&str>,
    is_folder: bool,
    query: &str,
) -> Vec<std::ops::Range<usize>> {
    if !is_folder && let Some(ranges) = githunk_core::fuzzy_match_ranges(text, query) {
        return ranges;
    }

    if !is_folder
        && let Some(full) = full_search_text
        && let Some(prefix_len) = full.len().checked_sub(text.len())
        && full.is_char_boundary(prefix_len)
        && &full[prefix_len..] == text
        && let Some(full_ranges) = githunk_core::fuzzy_match_ranges(full, query)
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
        if let Some(ranges) = githunk_core::fuzzy_match_ranges(text, token) {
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
pub(crate) enum EntryVisibilityState {
    Normal,
    Soloed,
    Hidden,
}

pub(crate) fn entry_visibility_target(entry: &SidebarEntry) -> Option<VisibilityTarget> {
    if let Some(host) = &entry.remote_host {
        return Some(VisibilityTarget::Remote(host.clone()));
    }
    if let Some(SidebarTarget::Branch(name)) = &entry.target {
        if entry.group == SidebarGroup::Remote {
            return Some(VisibilityTarget::RemoteBranch(name.clone()));
        }
        if entry.group == SidebarGroup::Local {
            return Some(VisibilityTarget::LocalBranch(name.clone()));
        }
    }
    None
}

pub(crate) fn entry_visibility_state(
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

pub(crate) fn compact_status_count(count: usize) -> String {
    if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

pub(crate) fn entry_leading_icon(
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

pub(crate) fn render_worktree_indicators(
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

pub(crate) fn render_submodule_indicators(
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

pub(crate) fn entry_hover_tooltip(
    explicit_tooltip: Option<SharedString>,
    fallback_label: SharedString,
) -> Option<SharedString> {
    if let Some(tooltip) = explicit_tooltip {
        Some(tooltip)
    } else if !fallback_label.is_empty() {
        Some(fallback_label)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{entry_hover_tooltip, entry_visibility_target};
    use crate::ui::sidebar::{SidebarEntry, SidebarGroup, SidebarTarget, VisibilityTarget};

    #[test]
    fn entry_hover_tooltip_prefers_explicit_and_uses_plain_fallback_label() {
        assert_eq!(
            entry_hover_tooltip(Some("main · /repo".into()), "main".into()),
            Some("main · /repo".into())
        );
        assert_eq!(
            entry_hover_tooltip(None, "feature/auth/login".into()),
            Some("feature/auth/login".into())
        );
        assert_eq!(entry_hover_tooltip(None, "".into()), None);
    }

    #[test]
    fn entry_visibility_target_maps_local_remote_branch_and_host_entries() {
        let make_entry = |group: SidebarGroup, label: &str| SidebarEntry {
            id: gpui_kit::ElementId::Name(label.to_owned().into()),
            group,
            label: label.to_owned().into(),
            search_text: None,
            accessibility_label: None,
            tooltip: None,
            suffix: None,
            worktree_meta: None,
            submodule_meta: None,
            active: false,
            depth: 0,
            folder: None,
            remote_host: None,
            action: crate::ui::sidebar::model::EntryAction::Select,
            target: None,
        };

        let mut local = make_entry(SidebarGroup::Local, "main");
        local.target = Some(SidebarTarget::Branch("main".into()));
        assert_eq!(
            entry_visibility_target(&local),
            Some(VisibilityTarget::LocalBranch("main".into()))
        );

        let mut remote_branch = make_entry(SidebarGroup::Remote, "origin/main");
        remote_branch.target = Some(SidebarTarget::Branch("origin/main".into()));
        assert_eq!(
            entry_visibility_target(&remote_branch),
            Some(VisibilityTarget::RemoteBranch("origin/main".into()))
        );

        let mut remote_host = make_entry(SidebarGroup::Remote, "origin");
        remote_host.remote_host = Some("origin".into());
        assert_eq!(
            entry_visibility_target(&remote_host),
            Some(VisibilityTarget::Remote("origin".into()))
        );

        let mut tag = make_entry(SidebarGroup::Tags, "v1.0.0");
        tag.target = Some(SidebarTarget::Tag("v1.0.0".into()));
        assert_eq!(entry_visibility_target(&tag), None);
    }
}

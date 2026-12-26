use super::*;

pub(crate) struct SidebarEntryRenderCtx<'a> {
    pub(crate) entry: SidebarEntry,
    pub(crate) element_id: ElementId,
    pub(crate) selected: bool,
    pub(crate) compact: bool,
    pub(crate) search_query: &'a str,
    pub(crate) search_options: githunk_core::SearchOptions,
    pub(crate) compiled_search: Option<&'a githunk_core::CompiledSearchQuery>,
    pub(crate) visibility: &'a HistoryVisibility,
    pub(crate) tab: Entity<RepoTab>,
    pub(crate) host: SidebarHost,
    pub(crate) on_select: SelectSidebarEntry,
    pub(crate) owner: WeakEntity<SidebarView>,
    pub(crate) context_menu_entry: Option<ElementId>,
}

pub(crate) fn render_entry<V: Render>(
    ctx: SidebarEntryRenderCtx<'_>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> gpui_kit::AnyElement {
    let SidebarEntryRenderCtx {
        entry,
        element_id,
        selected,
        compact,
        search_query,
        search_options,
        compiled_search,
        visibility,
        tab,
        host,
        on_select,
        owner,
        context_menu_entry,
    } = ctx;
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
    let base_label = entry.accessibility_label().to_string();
    let accessibility_label = if folder.is_some() {
        let action = if expanded {
            crate::t!("sidebar.collapse_group")
        } else {
            crate::t!("sidebar.expand_group")
        };
        crate::t!(
            "sidebar.group_action",
            action = action,
            title = base_label.as_str()
        )
        .to_string()
    } else {
        base_label.clone()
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
    let row_tooltip = entry_hover_tooltip(entry.tooltip.clone(), base_label.into());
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
        .accessibility_label(accessibility_label)
        .when_some(folder.clone(), |this, _| this.aria_expanded(expanded))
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
                compiled_search,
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
            |this| match (visibility_state, entry_visibility_target(&entry)) {
                (EntryVisibilityState::Soloed, Some(solo_target)) => {
                    let stop_solo_label = crate::t!("sidebar_menu.stop_solo").to_string();
                    let solo_host = host.clone();
                    let solo_tab = tab.clone();
                    this.child(
                        Button::new(namespaced_id(&element_id, "sidebar-entry-stop-solo"))
                            .icon(Icon::new(AssetIconName::Eye).size_3())
                            .xsmall()
                            .ghost()
                            .p_0()
                            .focus_ring(false)
                            .flex_none()
                            .text_color(colors.success)
                            .tooltip(stop_solo_label.clone())
                            .accessibility_label(stop_solo_label)
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                (solo_host.on_toggle_solo)(&solo_tab, solo_target.clone(), cx);
                            }),
                    )
                }
                (EntryVisibilityState::Soloed, None) => this.child(
                    Icon::new(AssetIconName::Eye)
                        .size_3()
                        .flex_none()
                        .text_color(colors.success),
                ),
                (EntryVisibilityState::Hidden, _) => this.child(
                    Icon::new(AssetIconName::EyeOff)
                        .size_3()
                        .flex_none()
                        .text_color(colors.muted_foreground),
                ),
                (EntryVisibilityState::Normal, _) => unreachable!(),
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
                        compiled_search,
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
    let wrap_with_tooltip = |el: gpui_kit::AnyElement| -> gpui_kit::AnyElement {
        let Some(tooltip) = row_tooltip.clone() else {
            return el;
        };
        div()
            .id(namespaced_id(&element_id, "sidebar-entry-tooltip"))
            .w_full()
            .hoverable_tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
            })
            .child(el)
            .into_any_element()
    };
    let Some(target) = entry.target.clone() else {
        return wrap_with_tooltip(button.into_any_element());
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
        return wrap_with_tooltip(
            button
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
                .into_any_element(),
        );
    }
    wrap_with_tooltip(button.into_any_element())
}

pub(crate) struct SidebarEntryFocus(pub(crate) FocusHandle);

impl Focusable for SidebarEntryFocus {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.0.clone()
    }
}

/// Per-row menu state. The menu lives here rather than inside a `Popover` so
/// that `SidebarView::context_menu_entry` is the only thing that decides
/// whether a menu is open.
pub(crate) struct SidebarEntryUiState {
    pub(crate) focus: FocusHandle,
    pub(crate) menu: Option<Entity<PopupMenu>>,
    /// Where the menu's top-left corner goes, in window coordinates.
    pub(crate) menu_at: gpui_kit::Point<Pixels>,
    /// Bumped on every open, so a dismissal left over from a replaced menu
    /// cannot close the one that replaced it.
    pub(crate) epoch: u64,
    /// The row's painted bounds, the anchor for a keyboard-opened menu.
    pub(crate) bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Held while open so anything that steps aside for popups, such as an
    /// enclosing flyout, knows this menu is up.
    pub(crate) deferred: Option<gpui_kit::base::DeferredPopover>,
    pub(crate) subscription: Option<Subscription>,
}

pub fn render_collapsed(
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
                            flyout_compiled_search,
                            selected_id,
                            context_menu_entry,
                        ) = {
                            let view = flyout_view.read(cx);
                            let cached = &view.cache.groups[group.index()];
                            let Some(flyout_key) = view.key.clone() else {
                                return div();
                            };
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
                                cached.compiled_search.clone(),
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
                                SidebarEntriesRenderCtx {
                                    key: &flyout_key,
                                    group,
                                    entries,
                                    visible_indices,
                                    sizes: visible_sizes,
                                    scroll_handle,
                                    selected_id,
                                    actions: flyout_actions,
                                    owner: flyout_view.clone(),
                                    context_menu_entry,
                                    compiled_search: flyout_compiled_search,
                                    scope: SidebarScope::Rail,
                                },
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

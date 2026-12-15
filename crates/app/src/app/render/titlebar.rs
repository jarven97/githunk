use super::*;

impl GitHunk {
    fn resolve_repo_tab_identity<'a>(&'a self, repo: &'a RepoTab) -> (&'a Path, Option<&'a str>) {
        if let Some(entry) = self.tab_state.workspaces.repo_entry(&repo.session_id) {
            let alias = entry
                .display_name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty());
            return (entry.path.as_path(), alias);
        }
        let path = repo.root_repo_path.as_path();
        (path, self.tab_state.workspaces.display_name_for_path(path))
    }

    pub(super) fn titlebar_cache_key(
        &self,
        active: Option<AppTabId>,
        window: &Window,
        cx: &App,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        active.hash(&mut h);
        window.is_fullscreen().hash(&mut h);
        f32::from(window.rem_size()).to_bits().hash(&mut h);
        window.scale_factor().to_bits().hash(&mut h);
        current_ui_zoom(cx).to_bits().hash(&mut h);
        crate::i18n::current().hash(&mut h);

        let theme = cx.theme();
        std::mem::discriminant(&theme.mode).hash(&mut h);
        theme.colors.primary.h.to_bits().hash(&mut h);
        theme.colors.primary.s.to_bits().hash(&mut h);
        theme.colors.primary.l.to_bits().hash(&mut h);
        theme.colors.background.l.to_bits().hash(&mut h);
        theme.colors.title_bar.l.to_bits().hash(&mut h);

        self.tab_state.tabs.len().hash(&mut h);
        for tab in &self.tab_state.tabs {
            tab.id.hash(&mut h);
            if let Some(repo) = &tab.repository {
                let repo = repo.read(cx);
                let (root_path, alias) = self.resolve_repo_tab_identity(repo);
                repo.session_id.hash(&mut h);
                root_path.hash(&mut h);
                alias.hash(&mut h);
            }
        }
        self.tab_state.workspaces.should_group().hash(&mut h);
        for ws in self.tab_state.workspaces.workspaces() {
            ws.id.hash(&mut h);
            ws.name.hash(&mut h);
            ws.color.hash(&mut h);
            ws.collapsed_in_tabbar.hash(&mut h);
            ws.repositories.hash(&mut h);
        }
        std::mem::discriminant(&self.settings_form.settings.tab_bar_display_mode).hash(&mut h);
        self.settings_form.settings.open_in_app.hash(&mut h);
        if let Some((tab_id, side)) = self.tab_state.tab_drag_indicator {
            1u8.hash(&mut h);
            tab_id.hash(&mut h);
            std::mem::discriminant(&side).hash(&mut h);
        } else {
            0u8.hash(&mut h);
        }
        self.tab_state.pending_tab_bar_scroll.hash(&mut h);
        let scroll_offset = self.tab_state.tab_bar_scroll.offset();
        f32::from(scroll_offset.x).to_bits().hash(&mut h);

        h.finish()
    }

    #[inline(never)]
    pub(super) fn render_titlebar(
        &mut self,
        active: Option<AppTabId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = self.titlebar_cache_key(active, window, cx);
        let view = self.titlebar_view.clone();
        view.update(cx, |view, cx| view.sync(active, key, cx));
        view.cached(
            gpui_kit::StyleRefinement::default()
                .w_full()
                .h_10()
                .flex_shrink_0(),
        )
        .into_any_element()
    }

    #[inline(never)]
    pub(crate) fn render_titlebar_body(
        &mut self,
        active: Option<AppTabId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let repo_tab_count = self
            .tab_state
            .tabs
            .iter()
            .filter(|tab| tab.repository.is_some())
            .count();
        let duplicate_repository_names = if repo_tab_count <= 1 {
            HashSet::new()
        } else {
            let mut seen = HashSet::with_capacity(repo_tab_count);
            let mut duplicates = HashSet::new();
            for tab in &self.tab_state.tabs {
                if let Some(repository) = &tab.repository {
                    let repo = repository.read(cx);
                    let (root_path, alias) = self.resolve_repo_tab_identity(repo);
                    if alias.is_some() {
                        continue;
                    }
                    let name = root_path.file_name().map_or_else(
                        || root_path.display().to_string(),
                        |name| name.to_string_lossy().into_owned(),
                    );
                    if !seen.insert(name.clone()) {
                        duplicates.insert(name);
                    }
                }
            }
            duplicates
        };
        let tab_names: Vec<_> = self
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                if let Some(repository) = &tab.repository {
                    let repo = repository.read(cx);
                    let (root_path, alias) = self.resolve_repo_tab_identity(repo);
                    let name = alias.map(str::to_owned).unwrap_or_else(|| {
                        repository_tab_label_for_path(root_path, &duplicate_repository_names)
                    });
                    (
                        index,
                        tab.id,
                        name,
                        Some(root_path.to_path_buf()),
                        Some(repo.session_id.clone()),
                    )
                } else {
                    let name = match tab.id {
                        AppTabId::Hub => t!("hub.tab").to_string(),
                        AppTabId::Settings => t!("settings.title").to_string(),
                        AppTabId::Activity => t!("activity.tab").to_string(),
                        AppTabId::Repository(_) => unreachable!(),
                    };
                    (index, tab.id, name, None, None)
                }
            })
            .collect();
        let hover_background = if cx.theme().mode.is_dark() {
            colors.accent.opacity(0.5)
        } else {
            colors.accent
        };
        let tab_button_variant = ButtonCustomVariant::new(cx)
            .hover(cx.theme().transparent)
            .active(cx.theme().transparent);
        let tab_bar_scroll = self.tab_state.tab_bar_scroll.clone();
        let tab_bar_app = cx.weak_entity();
        let is_dark = cx.theme().is_dark();
        let hub_selected = active == Some(AppTabId::Hub);
        let workspaces_slice = self.tab_state.workspaces.workspaces();
        let should_group_tabs = self.tab_state.workspaces.should_group()
            && self.settings_form.settings.tab_bar_display_mode
                == TabBarDisplayMode::WorkspaceGroups;
        type ScrollableTabEntry = (usize, AppTabId, String, Option<PathBuf>, Option<String>);
        let scrollable_tabs: Vec<ScrollableTabEntry> = tab_names
            .into_iter()
            .filter(|(_, id, _, _, _)| !matches!(id, AppTabId::Hub | AppTabId::Activity))
            .collect();
        let last_app_tab_id = scrollable_tabs.last().map(|(_, id, _, _, _)| *id);
        let pinned_hub_tab = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .h_full()
            .pr_1()
            .child(
                Button::new("titlebar-add-repository")
                    .icon(Icon::new(AssetIconName::LayoutDashboard).size_4())
                    .custom(tab_button_variant)
                    .self_end()
                    .h_9()
                    .w_9()
                    .rounded_t_md()
                    .when(hub_selected, |btn| {
                        btn.bg(colors.accent).text_color(colors.accent_foreground)
                    })
                    .when(!hub_selected, |btn| btn.text_color(colors.muted_foreground))
                    .tooltip(t!("hub.tab").to_string())
                    .accessibility_label(t!("hub.tab").to_string())
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.open_hub(cx))),
            )
            .child(div().h_4().w_px().ml_1().flex_shrink_0().bg(colors.border));
        let total_tabs = scrollable_tabs.len();
        let tab_drag_indicator = self.tab_state.tab_drag_indicator;
        let tab_min_w = rems(8.).to_pixels(window.rem_size());
        let tab_max_w = rems(16.).to_pixels(window.rem_size());
        let menu_app = cx.weak_entity();
        let ws_list_for_tabs: std::rc::Rc<[(String, String)]> = if workspaces_slice.is_empty() {
            std::rc::Rc::from([])
        } else {
            std::rc::Rc::from(
                workspaces_slice
                    .iter()
                    .map(|ws| (ws.id.clone(), ws.name.clone()))
                    .collect::<Vec<_>>(),
            )
        };

        type WorkspaceTabGroupEntry = (
            Option<crate::workspaces::Workspace>,
            Vec<ScrollableTabEntry>,
        );
        let mut ordered_entries: Vec<WorkspaceTabGroupEntry> = Vec::new();
        if should_group_tabs {
            let mut remaining = scrollable_tabs;
            for ws in workspaces_slice {
                let mut grouped_for_ws = Vec::new();
                let mut next_remaining = Vec::new();
                for entry in remaining {
                    let belongs = entry
                        .4
                        .as_deref()
                        .and_then(|rid| self.tab_state.workspaces.workspace_for_repo_id(rid))
                        .or_else(|| {
                            entry
                                .3
                                .as_deref()
                                .and_then(|p| self.tab_state.workspaces.workspace_for_repo(p))
                        })
                        .is_some_and(|found| found.id == ws.id);
                    if belongs {
                        grouped_for_ws.push(entry);
                    } else {
                        next_remaining.push(entry);
                    }
                }
                remaining = next_remaining;
                if !grouped_for_ws.is_empty() {
                    ordered_entries.push((Some(ws.clone()), grouped_for_ws));
                }
            }
            if !remaining.is_empty() {
                ordered_entries.push((None, remaining));
            }
        } else {
            ordered_entries.push((None, scrollable_tabs));
        }

        let ws_group_count = ordered_entries
            .iter()
            .filter(|(ws, _)| ws.is_some())
            .count();
        let measured_pill_bounds: std::rc::Rc<
            std::cell::RefCell<Vec<Option<gpui_kit::Bounds<gpui_kit::Pixels>>>>,
        > = std::rc::Rc::new(std::cell::RefCell::new(vec![None; ws_group_count]));
        let measured_group_bounds: std::rc::Rc<
            std::cell::RefCell<Vec<Option<gpui_kit::Bounds<gpui_kit::Pixels>>>>,
        > = std::rc::Rc::new(std::cell::RefCell::new(vec![None; ws_group_count]));
        let measured_pill_edges: std::rc::Rc<std::cell::RefCell<Vec<StickyEdge>>> =
            std::rc::Rc::new(std::cell::RefCell::new(vec![
                StickyEdge::Natural;
                ws_group_count
            ]));
        let mut sticky_pills: Vec<StickyWorkspacePillItem> = Vec::with_capacity(ws_group_count);

        let pending_scroll_target = self.tab_state.pending_tab_bar_scroll.take();
        let tab_bar_scroll_for_reveal = self.tab_state.tab_bar_scroll.clone();
        let measured_for_reveal = std::rc::Rc::clone(&measured_pill_bounds);
        let make_reveal_probe = move |group_index: Option<usize>, is_collapsed_group: bool| {
            let scroll = tab_bar_scroll_for_reveal.clone();
            let measured = std::rc::Rc::clone(&measured_for_reveal);
            gpui_kit::canvas(
                |_, _, _| (),
                move |tab_bounds, _, window, _| {
                    let viewport = gpui_kit::base::ScrollbarHandle::viewport_bounds(&scroll);
                    if viewport.size.width <= px(0.0) || tab_bounds.size.width <= px(0.0) {
                        return;
                    }
                    let gap = f32::from(rems(0.25).to_pixels(window.rem_size()));
                    let (left_clearance, right_clearance) = {
                        let slots = measured.borrow();
                        let left_count = match group_index {
                            Some(idx) if is_collapsed_group => idx,
                            Some(idx) => idx + 1,
                            None => slots.len(),
                        };
                        let right_start = match group_index {
                            Some(idx) => idx + 1,
                            None => slots.len(),
                        };
                        let left_sum: f32 = slots
                            .iter()
                            .take(left_count)
                            .flatten()
                            .map(|b| f32::from(b.size.width) + gap)
                            .sum();
                        let right_sum: f32 = slots
                            .iter()
                            .skip(right_start)
                            .flatten()
                            .map(|b| f32::from(b.size.width) + gap)
                            .sum();
                        (px(left_sum), px(right_sum))
                    };
                    let pad = px(8.0);
                    let safe_left = viewport.left() + left_clearance;
                    let safe_right = viewport.right() - right_clearance;
                    let (target_left, target_right) = if safe_left < safe_right {
                        (safe_left, safe_right)
                    } else {
                        (viewport.left(), viewport.right())
                    };
                    let delta = if tab_bounds.left() < target_left {
                        target_left - tab_bounds.left() + pad
                    } else if tab_bounds.right() > target_right {
                        target_right - tab_bounds.right() - pad
                    } else {
                        return;
                    };
                    let content = gpui_kit::base::ScrollbarHandle::content_size(&scroll);
                    let max_offset = (content.width - viewport.size.width).max(px(0.0));
                    let current_x = scroll.offset().x.clamp(-max_offset, px(0.0));
                    let next_x = (current_x + delta).clamp(-max_offset, px(0.0));
                    if (next_x - current_x).abs() > px(0.5) {
                        scroll.set_offset(gpui_kit::point(next_x, px(0.0)));
                        window.refresh();
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full()
        };
        let mut rendered_elements: Vec<AnyElement> = Vec::new();
        let mut next_ws_group_idx = 0usize;
        for (group_ws, entries) in ordered_entries {
            let group_accent = group_ws.as_ref().map(|ws| ws.color.accent(is_dark));
            let mut group_elements: Vec<AnyElement> = Vec::new();
            let mut current_ws_group_idx: Option<usize> = None;
            if let Some(ws) = &group_ws {
                let pill_idx = next_ws_group_idx;
                next_ws_group_idx += 1;
                current_ws_group_idx = Some(pill_idx);
                let ws_id = ws.id.clone();
                let ws_name = ws.name.clone();
                let ws_color = ws.color;
                let collapsed = ws.collapsed_in_tabbar;
                let member_count = entries.len();
                let accent = ws_color.accent(is_dark);
                let pill_fg = ws_color.pill_fg(is_dark);
                let toggle_id = ws_id.clone();
                let menu_ws_id = ws_id.clone();
                let pill_menu_app = menu_app.clone();
                let pill_scroll = tab_bar_scroll.clone();
                let pill_click_scroll = tab_bar_scroll.clone();
                let pill_scroll_app = tab_bar_app.clone();
                let pill_bounds_for_click = std::rc::Rc::clone(&measured_pill_bounds);
                let pill_edges_for_click = std::rc::Rc::clone(&measured_pill_edges);
                let first_member_tab_id = entries.first().map(|(_, tab_id, _, _, _)| *tab_id);
                let pill_label = if collapsed {
                    format!("{ws_name} ({member_count})")
                } else {
                    ws_name.clone()
                };
                let pill = div()
                    .id(SharedString::from(format!("tabbar-ws-group:{ws_id}")))
                    .debug_selector(|| "tabbar-ws-group-pill".into())
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .h_6()
                    .px_2()
                    .rounded_md()
                    .bg(accent)
                    .text_color(pill_fg)
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .child(pill_label.clone())
                    .on_scroll(move |event, window, cx| {
                        let Some(delta) =
                            tab_bar_scroll_delta_x(event.delta, window.line_height(), false)
                        else {
                            return;
                        };
                        let content = gpui_kit::base::ScrollbarHandle::content_size(&pill_scroll);
                        let viewport =
                            gpui_kit::base::ScrollbarHandle::viewport_bounds(&pill_scroll);
                        let max_offset =
                            (content.width - viewport.size.width).max(gpui_kit::px(0.0));
                        let current = pill_scroll.offset().x.clamp(-max_offset, gpui_kit::px(0.0));
                        let next = (current + delta).clamp(-max_offset, gpui_kit::px(0.0));
                        if next != current {
                            pill_scroll.set_offset(gpui_kit::point(next, gpui_kit::px(0.0)));
                            pill_scroll_app.update(cx, |_, cx| cx.notify()).ok();
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    })
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(move |app, _, window, cx| {
                            let edge = pill_edges_for_click
                                .borrow()
                                .get(pill_idx)
                                .copied()
                                .unwrap_or(StickyEdge::Natural);
                            if edge != StickyEdge::Natural {
                                let viewport = gpui_kit::base::ScrollbarHandle::viewport_bounds(
                                    &pill_click_scroll,
                                );
                                let content = gpui_kit::base::ScrollbarHandle::content_size(
                                    &pill_click_scroll,
                                );
                                let gap = f32::from(rems(0.25).to_pixels(window.rem_size()));
                                let natural_xs_and_widths: Vec<(f32, f32)> = pill_bounds_for_click
                                    .borrow()
                                    .iter()
                                    .map(|slot| {
                                        slot.map(|b| (f32::from(b.left()), f32::from(b.size.width)))
                                            .unwrap_or((0.0, 0.0))
                                    })
                                    .collect();
                                if let Some(next_x) = compute_workspace_pill_jump_scroll_x(
                                    &natural_xs_and_widths,
                                    pill_idx,
                                    f32::from(viewport.left()),
                                    f32::from(viewport.size.width),
                                    f32::from(content.width),
                                    f32::from(pill_click_scroll.offset().x),
                                    gap,
                                ) {
                                    pill_click_scroll
                                        .set_offset(gpui_kit::point(px(next_x), px(0.0)));
                                }
                                if collapsed {
                                    app.set_workspace_tabbar_collapsed(&toggle_id, false, cx);
                                    if let Some(tab_id) = first_member_tab_id {
                                        app.tab_state.pending_tab_bar_scroll = Some(tab_id);
                                    }
                                }
                                cx.notify();
                                window.refresh();
                            } else {
                                app.toggle_workspace_tabbar_collapsed(&toggle_id, cx);
                            }
                        }),
                    )
                    .context_menu(move |mut menu, _window, _cx| {
                        let app_edit = pill_menu_app.clone();
                        let id_edit = menu_ws_id.clone();
                        let app_toggle = pill_menu_app.clone();
                        let id_toggle = menu_ws_id.clone();
                        let app_close = pill_menu_app.clone();
                        let id_close = menu_ws_id.clone();
                        let app_delete = pill_menu_app.clone();
                        let id_delete = menu_ws_id.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t!("workspace.edit").to_string())
                                .icon(AssetIconName::Settings)
                                .on_click(move |_, window, cx| {
                                    app_edit
                                        .update(cx, |app, cx| {
                                            app.open_edit_workspace_dialog(
                                                id_edit.clone(),
                                                window,
                                                cx,
                                            );
                                        })
                                        .ok();
                                }),
                        );
                        menu = menu.separator();
                        for color in WorkspaceColor::ALL {
                            let app_color = pill_menu_app.clone();
                            let id_color = menu_ws_id.clone();
                            menu = menu.item(
                                PopupMenuItem::new(color.label())
                                    .checked(color == ws_color)
                                    .on_click(move |_, _, cx| {
                                        app_color
                                            .update(cx, |app, cx| {
                                                app.set_workspace_color(&id_color, color, cx);
                                            })
                                            .ok();
                                    }),
                            );
                        }
                        let app_export = pill_menu_app.clone();
                        let id_export = menu_ws_id.clone();
                        menu = menu
                            .separator()
                            .item(
                                PopupMenuItem::new(t!("workspace.export_reviews").to_string())
                                    .icon(AssetIconName::Download)
                                    .on_click(move |_, window, cx| {
                                        app_export
                                            .update(cx, |app, cx| {
                                                app.open_multi_repo_review_export_dialog(
                                                    Some(id_export.clone()),
                                                    window,
                                                    cx,
                                                );
                                            })
                                            .ok();
                                    }),
                            )
                            .item(
                                PopupMenuItem::new(
                                    if collapsed {
                                        t!("workspace.expand_group")
                                    } else {
                                        t!("workspace.collapse_group")
                                    }
                                    .to_string(),
                                )
                                .on_click(move |_, _, cx| {
                                    app_toggle
                                        .update(cx, |app, cx| {
                                            app.toggle_workspace_tabbar_collapsed(&id_toggle, cx);
                                        })
                                        .ok();
                                }),
                            )
                            .item(
                                PopupMenuItem::new(t!("workspace.close_group_tabs").to_string())
                                    .on_click(move |_, _, cx| {
                                        app_close
                                            .update(cx, |app, cx| {
                                                app.close_workspace_tabs(&id_close, cx);
                                            })
                                            .ok();
                                    }),
                            )
                            .item(
                                PopupMenuItem::new(t!("workspace.delete").to_string()).on_click(
                                    move |_, _, cx| {
                                        app_delete
                                            .update(cx, |app, cx| {
                                                app.delete_workspace(&id_delete, cx);
                                            })
                                            .ok();
                                    },
                                ),
                            );
                        menu
                    })
                    .occlude(true);
                let debug_ws_id = ws_id.clone();
                let pill_wrapper = div()
                    .size_full()
                    .debug_selector(move || format!("tabbar-ws-group-pill:{debug_ws_id}"))
                    .child(pill);
                sticky_pills.push(StickyWorkspacePillItem {
                    element: pill_wrapper.into_any_element(),
                    accent,
                    show_underline: !collapsed,
                });
                let bounds_slot = std::rc::Rc::clone(&measured_pill_bounds);
                let pill_placeholder = div()
                    .relative()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .h_6()
                    .px_2()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .opacity(0.0)
                    .child(pill_label)
                    .child(
                        gpui_kit::canvas(
                            move |bounds, _, _| {
                                let mut slots = bounds_slot.borrow_mut();
                                if let Some(slot) = slots.get_mut(pill_idx) {
                                    *slot = Some(bounds);
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0()
                        .size_full(),
                    );
                let group_has_pending_target = pending_scroll_target
                    .is_some_and(|target| entries.iter().any(|(_, id, _, _, _)| *id == target));
                if collapsed {
                    let pill_el = div()
                        .relative()
                        .flex()
                        .flex_shrink_0()
                        .h_9()
                        .items_center()
                        .child(pill_placeholder)
                        .when(group_has_pending_target, |el| {
                            el.child(make_reveal_probe(Some(pill_idx), true))
                        })
                        .into_any_element();
                    rendered_elements.push(pill_el);
                    continue;
                }
                group_elements.push(pill_placeholder.into_any_element());
            }
            for (index, id, name, path, session_id) in entries {
                let selected = active == Some(id);
                let key = id.key();
                let element_kind = match id {
                    AppTabId::Repository(_) => "repo-tab",
                    _ => "tool-tab",
                };
                let container_kind = match id {
                    AppTabId::Repository(_) => "repo-tab-container",
                    _ => "tool-tab-container",
                };
                let hover_group = gpui_kit::SharedString::from(format!("app-tab-{key}"));
                let drag_label = name.clone();
                let indicator_side = tab_drag_indicator
                    .filter(|&(target, _)| target == id)
                    .map(|(_, side)| side);
                let menu_app = menu_app.clone();
                let menu_path = path.clone();
                let menu_ws_list = std::rc::Rc::clone(&ws_list_for_tabs);
                let current_repo_ws_id = session_id
                    .as_deref()
                    .and_then(|rid| self.tab_state.workspaces.workspace_for_repo_id(rid))
                    .or_else(|| {
                        path.as_deref()
                            .and_then(|p| self.tab_state.workspaces.workspace_for_repo(p))
                    })
                    .map(|ws| ws.id.clone());
                let only_hub_tab = total_tabs == 1 && id == AppTabId::Hub;
                let tab_el = div()
                    .id((container_kind, key))
                    .group(hover_group.clone())
                    .relative()
                    .flex()
                    .flex_row()
                    .flex_shrink_0()
                    .h_9()
                    .min_w(tab_min_w)
                    .max_w(tab_max_w)
                    .items_center()
                    .rounded_t_md()
                    .when(selected, |tab| tab.bg(colors.accent))
                    .when(!selected, |tab| {
                        tab.group_hover(hover_group.clone(), |tab| tab.bg(hover_background))
                    })
                    .on_drag(id, move |_, _, _, cx| {
                        cx.new(|_| DraggedAppTabLabel(drag_label.clone()))
                    })
                    .on_drag_move::<AppTabId>(cx.listener(
                        move |app, event: &DragMoveEvent<AppTabId>, _, cx| {
                            let pos = event.event.position;
                            let hit = pos.y >= event.bounds.top() - px(4.0)
                                && pos.y <= event.bounds.bottom() + px(4.0)
                                && pos.x >= event.bounds.left() - px(2.0)
                                && pos.x <= event.bounds.right() + px(2.0);
                            if !hit {
                                let handing_to_trailing = index + 1 == total_tabs
                                    && app.tab_state.tab_drag_indicator
                                        == Some((id, DragInsertSide::After))
                                    && pos.x >= event.bounds.right()
                                    && pos.y >= event.bounds.top() - px(8.0)
                                    && pos.y <= event.bounds.bottom() + px(8.0);
                                if !handing_to_trailing
                                    && app
                                        .tab_state
                                        .tab_drag_indicator
                                        .is_some_and(|(target, _)| target == id)
                                {
                                    app.tab_state.tab_drag_indicator = None;
                                    cx.notify();
                                }
                                return;
                            }
                            let dragged = *event.drag(cx);
                            let next = if dragged == id {
                                None
                            } else {
                                let dragged_index = app.app_tab_index(dragged);
                                let side = if dragged_index.is_some_and(|from| from + 1 == index) {
                                    DragInsertSide::After
                                } else if dragged_index.is_some_and(|from| index + 1 == from)
                                    || pos.x < event.bounds.center().x
                                {
                                    DragInsertSide::Before
                                } else {
                                    DragInsertSide::After
                                };
                                Some((id, side))
                            };
                            if app.tab_state.tab_drag_indicator != next {
                                app.tab_state.tab_drag_indicator = next;
                                cx.notify();
                            }
                        },
                    ))
                    .on_drop(cx.listener(move |app, dragged: &AppTabId, _, cx| {
                        app.drop_app_tab(*dragged, id, cx);
                    }))
                    .when_some(indicator_side, |tab, side| {
                        let bar = div()
                            .absolute()
                            .top_1()
                            .bottom_1()
                            .w(px(2.0))
                            .rounded_full()
                            .bg(colors.primary);
                        let bar = match side {
                            DragInsertSide::Before => bar.left(px(-2.0)),
                            DragInsertSide::After => bar.right(px(-2.0)),
                        };
                        tab.child(bar)
                    })
                    .context_menu(move |menu, window, cx| {
                        let app_close = menu_app.clone();
                        let app_others = menu_app.clone();
                        let app_right = menu_app.clone();
                        let app_left = menu_app.clone();
                        let app_all = menu_app.clone();
                        let mut menu = menu;
                        if !only_hub_tab {
                            menu = menu.item(
                                PopupMenuItem::new(t!("tabs.close").to_string()).on_click(
                                    move |_, _, cx| {
                                        app_close
                                            .update(cx, |app, cx| {
                                                if let Some(i) = app.app_tab_index(id) {
                                                    app.close_tab(i, cx);
                                                }
                                            })
                                            .ok();
                                    },
                                ),
                            );
                        }
                        menu = menu
                            .item(
                                PopupMenuItem::new(t!("tabs.close_others").to_string())
                                    .disabled(total_tabs <= 1)
                                    .on_click(move |_, _, cx| {
                                        app_others
                                            .update(cx, |app, cx| {
                                                app.close_other_tabs(id, cx);
                                            })
                                            .ok();
                                    }),
                            )
                            .item(
                                PopupMenuItem::new(t!("tabs.close_to_right").to_string())
                                    .disabled(index + 1 >= total_tabs)
                                    .on_click(move |_, _, cx| {
                                        app_right
                                            .update(cx, |app, cx| {
                                                app.close_tabs_to_right(id, cx);
                                            })
                                            .ok();
                                    }),
                            )
                            .item(
                                PopupMenuItem::new(t!("tabs.close_to_left").to_string())
                                    .disabled(index == 0)
                                    .on_click(move |_, _, cx| {
                                        app_left
                                            .update(cx, |app, cx| {
                                                app.close_tabs_to_left(id, cx);
                                            })
                                            .ok();
                                    }),
                            );
                        if !only_hub_tab {
                            menu = menu.item(
                                PopupMenuItem::new(t!("tabs.close_all").to_string()).on_click(
                                    move |_, _, cx| {
                                        app_all
                                            .update(cx, |app, cx| {
                                                app.close_all_tabs(cx);
                                            })
                                            .ok();
                                    },
                                ),
                            );
                        }
                        if let Some(repo_path) = menu_path.clone() {
                            let rename_path = repo_path.clone();
                            let copy_path = repo_path.clone();
                            let open_path = repo_path;
                            let app_rename = menu_app.clone();
                            menu = menu
                                .separator()
                                .item(
                                    PopupMenuItem::new(t!("hub.rename_repo").to_string())
                                        .icon(AssetIconName::Pencil)
                                        .on_click(move |_, window, cx| {
                                            app_rename
                                                .update(cx, |app, cx| {
                                                    app.open_rename_repository_dialog(
                                                        rename_path.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                })
                                                .ok();
                                        }),
                                )
                                .item(
                                    PopupMenuItem::new(t!("files.copy_path").to_string())
                                        .icon(AssetIconName::Copy)
                                        .on_click(move |_, _, cx| {
                                            cx.write_to_clipboard(
                                                gpui_kit::ClipboardItem::new_string(
                                                    copy_path.display().to_string(),
                                                ),
                                            );
                                        }),
                                );
                            menu = GitHunk::append_open_with_menu_for_path(
                                menu_app.clone(),
                                menu,
                                open_path,
                                false,
                                window,
                                cx,
                            );
                            if !menu_ws_list.is_empty()
                                && let Some(ws_repo_path) = menu_path.clone()
                            {
                                menu = menu.separator();
                                for (ws_id, ws_name) in menu_ws_list.iter() {
                                    let app_assign = menu_app.clone();
                                    let assign_path = ws_repo_path.clone();
                                    let target_ws_id = ws_id.clone();
                                    let is_member =
                                        current_repo_ws_id.as_deref() == Some(ws_id.as_str());
                                    menu =
                                        menu.item(
                                            PopupMenuItem::new(format!(
                                                "{}: {}",
                                                t!("workspace.move_to"),
                                                ws_name
                                            ))
                                            .checked(is_member)
                                            .on_click(move |_, _, cx| {
                                                app_assign
                                                    .update(cx, |app, cx| {
                                                        app.assign_repo_to_workspace(
                                                            &assign_path,
                                                            Some(&target_ws_id),
                                                            cx,
                                                        );
                                                    })
                                                    .ok();
                                            }),
                                        );
                                }
                                if current_repo_ws_id.is_some() {
                                    let app_unassign = menu_app.clone();
                                    let unassign_path = ws_repo_path;
                                    menu = menu.item(
                                        PopupMenuItem::new(
                                            t!("workspace.remove_from_group").to_string(),
                                        )
                                        .on_click(
                                            move |_, _, cx| {
                                                app_unassign
                                                    .update(cx, |app, cx| {
                                                        app.assign_repo_to_workspace(
                                                            &unassign_path,
                                                            None,
                                                            cx,
                                                        );
                                                    })
                                                    .ok();
                                            },
                                        ),
                                    );
                                }
                            }
                        }
                        menu
                    })
                    .occlude(true)
                    .child(
                        Button::new((element_kind, key))
                            .label(name.clone())
                            .custom(tab_button_variant)
                            .large()
                            .h_full()
                            .when(only_hub_tab, |button| button.px_3())
                            .when(!only_hub_tab, |button| button.pl_3().pr_1())
                            .flex_1()
                            .min_w_0()
                            .when_some(path, |button, path| {
                                button
                                    .tooltip(path.display().to_string())
                                    .accessibility_label(format!("{name}: {}", path.display()))
                            })
                            .when(selected, |tab| tab.text_color(colors.accent_foreground))
                            .when(!selected, |tab| tab.text_color(colors.muted_foreground))
                            .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                app.activate_app_tab(index, cx);
                            })),
                    )
                    .when(!only_hub_tab, |tab| {
                        tab.child(
                            div()
                                .flex_shrink_0()
                                .when(id == AppTabId::Hub, |close| {
                                    close.debug_selector(|| "close-hub-tab".into())
                                })
                                .when(!selected, |close| {
                                    close
                                        .opacity(0.)
                                        .group_hover(hover_group, |close| close.opacity(1.))
                                })
                                .child(
                                    Button::new(("close-app-tab", key))
                                        .icon(Icon::new(AssetIconName::X))
                                        .custom(tab_button_variant)
                                        .small()
                                        .mr_1p5()
                                        .flex_shrink_0()
                                        .accessibility_label(
                                            t!("titlebar.close_tab", name = name).to_string(),
                                        )
                                        .when(selected, |tab| {
                                            tab.text_color(colors.accent_foreground)
                                        })
                                        .when(!selected, |tab| {
                                            tab.text_color(colors.muted_foreground)
                                        })
                                        .on_click(cx.listener(
                                            move |app, _: &ClickEvent, _, cx| {
                                                app.close_tab(index, cx);
                                            },
                                        )),
                                ),
                        )
                    });
                let tab_el = if pending_scroll_target == Some(id) {
                    div()
                        .relative()
                        .flex_shrink_0()
                        .child(tab_el)
                        .child(make_reveal_probe(current_ws_group_idx, false))
                        .into_any_element()
                } else {
                    tab_el.into_any_element()
                };
                if group_ws.is_some() {
                    group_elements.push(tab_el);
                } else {
                    rendered_elements.push(tab_el);
                }
            }
            if let Some(accent) = group_accent {
                let group_bounds_slot = std::rc::Rc::clone(&measured_group_bounds);
                let group_idx = current_ws_group_idx;
                rendered_elements.push(
                    div()
                        .flex()
                        .flex_row()
                        .flex_shrink_0()
                        .h_9()
                        .items_center()
                        .relative()
                        .gap_1()
                        .children(group_elements)
                        .when_some(group_idx, |group_div, idx| {
                            group_div.child(
                                gpui_kit::canvas(
                                    move |bounds, _, _| {
                                        let mut slots = group_bounds_slot.borrow_mut();
                                        if let Some(slot) = slots.get_mut(idx) {
                                            *slot = Some(bounds);
                                        }
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0()
                                .size_full(),
                            )
                        })
                        .child(
                            div()
                                .debug_selector(|| "tabbar-ws-group-underline".into())
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .h(px(2.0))
                                .bg(accent),
                        )
                        .into_any_element(),
                );
            }
        }
        let tab_bar = div()
            .debug_selector(|| "app-tab-bar".into())
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(pinned_hub_tab)
            .child(
                div()
                    .id("app-tabs-viewport-wrapper")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .on_scroll(move |event, window, cx| {
                        let Some(delta) =
                            tab_bar_scroll_delta_x(event.delta, window.line_height(), true)
                        else {
                            return;
                        };
                        let content =
                            gpui_kit::base::ScrollbarHandle::content_size(&tab_bar_scroll);
                        let viewport =
                            gpui_kit::base::ScrollbarHandle::viewport_bounds(&tab_bar_scroll);
                        let max_offset =
                            (content.width - viewport.size.width).max(gpui_kit::px(0.0));
                        let current = tab_bar_scroll
                            .offset()
                            .x
                            .clamp(-max_offset, gpui_kit::px(0.0));
                        let next = (current + delta).clamp(-max_offset, gpui_kit::px(0.0));
                        if next != current {
                            tab_bar_scroll.set_offset(gpui_kit::point(next, gpui_kit::px(0.0)));
                            tab_bar_app.update(cx, |_, cx| cx.notify()).ok();
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    })
                    .child(
                        div()
                            .id("app-tabs-viewport")
                            .absolute()
                            .inset_0()
                            .flex()
                            .flex_row()
                            .items_end()
                            .gap_1()
                            .overflow_x_scroll()
                            .lock_scroll_axis()
                            .track_scroll(&self.tab_state.tab_bar_scroll)
                            .on_drag_move::<AppTabId>(cx.listener(
                                |app, event: &DragMoveEvent<AppTabId>, _, cx| {
                                    app.update_app_tab_drag_auto_scroll(
                                        event.event.position,
                                        event.bounds,
                                        cx,
                                    );
                                },
                            ))
                            .children(rendered_elements)
                            .when_some(last_app_tab_id, |viewport, last_id| {
                                viewport.child(
                                    div()
                                        .id("app-tabs-trailing-drop")
                                        .flex_1()
                                        .min_w(px(24.0))
                                        .h_full()
                                        .on_drag_move::<AppTabId>(cx.listener(
                                            move |app, event: &DragMoveEvent<AppTabId>, _, cx| {
                                                let pos = event.event.position;
                                                let in_y = pos.y >= event.bounds.top() - px(8.0)
                                                    && pos.y <= event.bounds.bottom() + px(8.0);
                                                let in_trailing = in_y
                                                    && pos.x >= event.bounds.left() - px(4.0)
                                                    && pos.x <= event.bounds.right() + px(64.0);
                                                if in_trailing {
                                                    let dragged = *event.drag(cx);
                                                    let next = (dragged != last_id).then_some((
                                                        last_id,
                                                        DragInsertSide::After,
                                                    ));
                                                    if app.tab_state.tab_drag_indicator != next {
                                                        app.tab_state.tab_drag_indicator = next;
                                                        cx.notify();
                                                    }
                                                } else if (!in_y
                                                    || pos.x > event.bounds.right() + px(64.0))
                                                    && app.tab_state.tab_drag_indicator
                                                        == Some((last_id, DragInsertSide::After))
                                                {
                                                    app.tab_state.tab_drag_indicator = None;
                                                    cx.notify();
                                                }
                                            },
                                        ))
                                        .on_drop(cx.listener(|app, dragged: &AppTabId, _, cx| {
                                            app.drop_app_tab_at_indicator(*dragged, cx);
                                        })),
                                )
                            }),
                    )
                    .when(!sticky_pills.is_empty(), |wrapper| {
                        wrapper.child(StickyWorkspaceTagsOverlay {
                            measured_bounds: measured_pill_bounds,
                            measured_group_bounds,
                            measured_edges: measured_pill_edges,
                            pills: sticky_pills,
                            backdrop_color: colors.title_bar,
                            divider_color: colors.border.opacity(0.6),
                        })
                    }),
            );
        let show_tab_mode_toggle = self.tab_state.workspaces.should_group();
        let tab_mode_grouped =
            self.settings_form.settings.tab_bar_display_mode == TabBarDisplayMode::WorkspaceGroups;
        let titlebar_actions = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .pl_2()
            .when(!cfg!(target_os = "windows"), |actions| actions.pr_2())
            .when(cfg!(target_os = "windows"), |actions| {
                actions.pr(rems(10.5).to_pixels(window.rem_size()))
            })
            .when(show_tab_mode_toggle, |actions| {
                actions
                    .child(
                        Button::new("titlebar-tab-bar-mode")
                            .icon(Icon::new(if tab_mode_grouped {
                                AssetIconName::Layers
                            } else {
                                AssetIconName::PanelTop
                            }))
                            .ghost()
                            .p_0()
                            .tooltip(
                                if tab_mode_grouped {
                                    t!("workspace.tab_mode_grouped")
                                } else {
                                    t!("workspace.tab_mode_flat")
                                }
                                .to_string(),
                            )
                            .accessibility_label(
                                if tab_mode_grouped {
                                    t!("workspace.tab_mode_grouped")
                                } else {
                                    t!("workspace.tab_mode_flat")
                                }
                                .to_string(),
                            )
                            .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                                app.toggle_tab_bar_display_mode(cx);
                            })),
                    )
                    .child(div().h_3p5().w_px().flex_shrink_0().bg(colors.border))
            })
            .child(
                Button::new("titlebar-command-palette")
                    .icon(Icon::new(AssetIconName::Search))
                    .ghost()
                    .p_0()
                    .tooltip(t!("command_palette.tooltip").to_string())
                    .accessibility_label(t!("command_palette.title").to_string())
                    .on_click(cx.listener(|app, _: &ClickEvent, window, cx| {
                        app.open_command_palette(window, cx);
                    })),
            )
            .child(div().h_3p5().w_px().flex_shrink_0().bg(colors.border))
            .child(
                Button::new("titlebar-settings")
                    .ghost()
                    .size_8()
                    .p_0()
                    .icon(Icon::new(AssetIconName::Settings))
                    .tooltip(t!("settings.title").to_string())
                    .accessibility_label(t!("settings.title").to_string())
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.open_settings(cx))),
            );

        let titlebar = div()
            .debug_selector(|| "app-titlebar".into())
            .size_full()
            .relative()
            .flex_shrink_0()
            .on_drop(cx.listener(|app, dragged: &AppTabId, _, cx| {
                app.drop_app_tab_at_indicator(*dragged, cx);
            }))
            .child(
                TitleBar::new()
                    .h_10()
                    .when(cfg!(target_os = "macos") && window.is_fullscreen(), |bar| {
                        bar.pl_0()
                    })
                    .child(tab_bar)
                    .child(titlebar_actions),
            );
        titlebar.into_any_element()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StickyEdge {
    Natural,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct StickyPillPlacement {
    x: f32,
    edge: StickyEdge,
}

fn compute_sticky_workspace_pill_xs(
    natural_xs_and_widths: &[(f32, f32)],
    viewport_left: f32,
    viewport_right: f32,
    gap: f32,
) -> Vec<StickyPillPlacement> {
    let count = natural_xs_and_widths.len();
    if count == 0 {
        return Vec::new();
    }
    let mut left_prefix = vec![0.0f32; count];
    let mut acc = 0.0f32;
    for (i, &(_, w)) in natural_xs_and_widths.iter().enumerate() {
        left_prefix[i] = acc;
        acc += w + gap;
    }
    let mut right_suffix = vec![0.0f32; count];
    let mut acc = 0.0f32;
    for i in (0..count).rev() {
        right_suffix[i] = acc;
        acc += natural_xs_and_widths[i].1 + gap;
    }
    natural_xs_and_widths
        .iter()
        .enumerate()
        .map(|(i, &(nat_x, width))| {
            let min_x = viewport_left + left_prefix[i];
            let max_x = viewport_right - width - right_suffix[i];
            let x = if min_x <= max_x {
                nat_x.clamp(min_x, max_x)
            } else {
                min_x
            };
            let edge = if x > nat_x + 0.5 {
                StickyEdge::Left
            } else if x < nat_x - 0.5 {
                StickyEdge::Right
            } else {
                StickyEdge::Natural
            };
            StickyPillPlacement { x, edge }
        })
        .collect()
}

/// Computes the target horizontal scroll offset (`<= 0.0`) that brings the
/// workspace pill at `target_idx` to its leading natural position right after
/// any preceding left-stuck pills.
fn compute_workspace_pill_jump_scroll_x(
    natural_xs_and_widths: &[(f32, f32)],
    target_idx: usize,
    viewport_left: f32,
    viewport_width: f32,
    content_width: f32,
    current_scroll_x: f32,
    gap: f32,
) -> Option<f32> {
    let &(nat_x, _) = natural_xs_and_widths.get(target_idx)?;
    if viewport_width <= 0.0 {
        return None;
    }
    let left_prefix: f32 = natural_xs_and_widths
        .iter()
        .take(target_idx)
        .map(|&(_, w)| w + gap)
        .sum();
    let target_left = viewport_left + left_prefix;
    let delta = target_left - nat_x;
    let max_offset = (content_width - viewport_width).max(0.0);
    let clamped_current = current_scroll_x.clamp(-max_offset, 0.0);
    Some((clamped_current + delta).clamp(-max_offset, 0.0))
}

/// Maps a scroll wheel / trackpad delta to a horizontal tab-bar scroll delta.
///
/// When `only_vertical_fallback` is `true`, non-zero horizontal deltas return
/// `None` so the underlying `.overflow_x_scroll()` container handles native
/// horizontal swipes while vertical mouse wheels still scroll horizontally.
fn tab_bar_scroll_delta_x(
    delta: gpui_kit::ScrollDelta,
    line_height: gpui_kit::Pixels,
    only_vertical_fallback: bool,
) -> Option<gpui_kit::Pixels> {
    match delta {
        gpui_kit::ScrollDelta::Pixels(pixels) => {
            if pixels.x != px(0.0) {
                (!only_vertical_fallback).then_some(pixels.x)
            } else if pixels.y != px(0.0) {
                Some(pixels.y)
            } else {
                None
            }
        }
        gpui_kit::ScrollDelta::Lines(lines) => {
            if lines.x != 0.0 {
                (!only_vertical_fallback).then(|| line_height * lines.x)
            } else if lines.y != 0.0 {
                Some(line_height * lines.y)
            } else {
                None
            }
        }
    }
}

fn compute_stuck_underline_span(
    edge: StickyEdge,
    pill_x: f32,
    pill_width: f32,
    group_x_range: Option<(f32, f32)>,
    left_rail_right: Option<f32>,
    right_rail_left: Option<f32>,
    is_innermost_on_edge: bool,
) -> (f32, f32) {
    let mut start = pill_x;
    let mut end = pill_x + pill_width;
    if !is_innermost_on_edge {
        return (start, end);
    }
    if let Some((group_left, group_right)) = group_x_range {
        match edge {
            StickyEdge::Left => {
                if let Some(rail_right) = left_rail_right
                    && group_right > end
                {
                    end = group_right.min(rail_right);
                }
            }
            StickyEdge::Right => {
                if let Some(rail_left) = right_rail_left
                    && group_left < start
                {
                    start = group_left.max(rail_left);
                }
            }
            StickyEdge::Natural => {}
        }
    }
    (start, end)
}

struct StickyWorkspacePillItem {
    element: AnyElement,
    accent: gpui_kit::Hsla,
    show_underline: bool,
}

struct StickyWorkspaceTagsOverlay {
    measured_bounds:
        std::rc::Rc<std::cell::RefCell<Vec<Option<gpui_kit::Bounds<gpui_kit::Pixels>>>>>,
    measured_group_bounds:
        std::rc::Rc<std::cell::RefCell<Vec<Option<gpui_kit::Bounds<gpui_kit::Pixels>>>>>,
    measured_edges: std::rc::Rc<std::cell::RefCell<Vec<StickyEdge>>>,
    pills: Vec<StickyWorkspacePillItem>,
    backdrop_color: gpui_kit::Hsla,
    divider_color: gpui_kit::Hsla,
}

struct StickyWorkspaceTagsPrepaint {
    viewport_bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
    left_rail: Option<gpui_kit::Bounds<gpui_kit::Pixels>>,
    right_rail: Option<gpui_kit::Bounds<gpui_kit::Pixels>>,
    stuck_underlines: Vec<(gpui_kit::Bounds<gpui_kit::Pixels>, gpui_kit::Hsla)>,
    painted_indices: Vec<usize>,
}

impl gpui_kit::Element for StickyWorkspaceTagsOverlay {
    type RequestLayoutState = ();
    type PrepaintState = Option<StickyWorkspaceTagsPrepaint>;

    fn id(&self) -> Option<gpui_kit::ElementId> {
        Some(gpui_kit::ElementId::Name(
            "tabbar-sticky-workspace-tags-overlay".into(),
        ))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    #[allow(clippy::field_reassign_with_default)]
    fn request_layout(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui_kit::LayoutId, Self::RequestLayoutState) {
        let mut style = gpui_kit::Style::default();
        style.position = gpui_kit::Position::Absolute;
        style.inset.top = px(0.0).into();
        style.inset.left = px(0.0).into();
        style.size = gpui_kit::size(
            gpui_kit::relative(1.0).into(),
            gpui_kit::relative(1.0).into(),
        );
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if bounds.size.width <= px(0.0) || self.pills.is_empty() {
            return None;
        }
        let measured = self.measured_bounds.borrow();
        let mut active_indices = Vec::with_capacity(self.pills.len());
        let mut nat_bounds_list = Vec::with_capacity(self.pills.len());
        let mut nat_pairs = Vec::with_capacity(self.pills.len());
        for idx in 0..self.pills.len() {
            if let Some(nat) = measured.get(idx).and_then(|slot| *slot) {
                active_indices.push(idx);
                nat_bounds_list.push(nat);
                nat_pairs.push((f32::from(nat.origin.x), f32::from(nat.size.width)));
            }
        }
        drop(measured);
        if active_indices.is_empty() {
            return None;
        }

        let gap = f32::from(rems(0.25).to_pixels(window.rem_size()));
        let viewport_left = f32::from(bounds.left());
        let viewport_right = f32::from(bounds.right());
        let placements =
            compute_sticky_workspace_pill_xs(&nat_pairs, viewport_left, viewport_right, gap);

        let mut max_left_stuck_right: Option<f32> = None;
        let mut min_right_stuck_left: Option<f32> = None;
        for (&(_, width), placement) in nat_pairs.iter().zip(placements.iter()) {
            match placement.edge {
                StickyEdge::Left => {
                    let right = placement.x + width;
                    max_left_stuck_right = Some(match max_left_stuck_right {
                        Some(prev) => prev.max(right),
                        None => right,
                    });
                }
                StickyEdge::Right => {
                    min_right_stuck_left = Some(match min_right_stuck_left {
                        Some(prev) => prev.min(placement.x),
                        None => placement.x,
                    });
                }
                StickyEdge::Natural => {}
            }
        }

        let left_rail = max_left_stuck_right.and_then(|right_edge| {
            let rail_right = (right_edge + gap).min(viewport_right);
            let width = rail_right - viewport_left;
            (width > 0.0).then(|| {
                gpui_kit::Bounds::new(bounds.origin, gpui_kit::size(px(width), bounds.size.height))
            })
        });
        let left_rail_right = left_rail
            .map(|r| f32::from(r.right()))
            .unwrap_or(viewport_left);
        let right_rail = min_right_stuck_left.and_then(|left_edge| {
            let rail_left = (left_edge - gap).max(left_rail_right);
            let width = viewport_right - rail_left;
            (width > 0.0).then(|| {
                gpui_kit::Bounds::new(
                    gpui_kit::point(px(rail_left), bounds.origin.y),
                    gpui_kit::size(px(width), bounds.size.height),
                )
            })
        });

        let last_left_pos = placements.iter().rposition(|p| p.edge == StickyEdge::Left);
        let first_right_pos = placements.iter().position(|p| p.edge == StickyEdge::Right);
        let left_rail_right_opt = left_rail.map(|r| f32::from(r.right()));
        let right_rail_left_opt = right_rail.map(|r| f32::from(r.left()));
        let group_bounds_snapshot = self.measured_group_bounds.borrow();

        let mut stuck_underlines = Vec::new();
        window.with_content_mask(Some(gpui_kit::ContentMask { bounds }), |window| {
            if let Some(rail) = left_rail {
                window.insert_hitbox(rail, gpui_kit::HitboxBehavior::BlockMouse);
            }
            if let Some(rail) = right_rail {
                window.insert_hitbox(rail, gpui_kit::HitboxBehavior::BlockMouse);
            }
            {
                let mut edges = self.measured_edges.borrow_mut();
                edges.fill(StickyEdge::Natural);
                for (&pill_idx, &placement) in active_indices.iter().zip(placements.iter()) {
                    if let Some(slot) = edges.get_mut(pill_idx) {
                        *slot = placement.edge;
                    }
                }
            }
            for (pos, ((&pill_idx, &nat), &placement)) in active_indices
                .iter()
                .zip(nat_bounds_list.iter())
                .zip(placements.iter())
                .enumerate()
            {
                let item = &mut self.pills[pill_idx];
                let available = gpui_kit::size(
                    gpui_kit::AvailableSpace::Definite(nat.size.width),
                    gpui_kit::AvailableSpace::Definite(nat.size.height),
                );
                item.element.layout_as_root(available, window, cx);
                item.element.prepaint_at(
                    gpui_kit::point(px(placement.x), nat.origin.y),
                    window,
                    cx,
                );
                if placement.edge != StickyEdge::Natural && item.show_underline {
                    let group_bounds = group_bounds_snapshot.get(pill_idx).and_then(|slot| *slot);
                    let is_innermost = match placement.edge {
                        StickyEdge::Left => last_left_pos == Some(pos),
                        StickyEdge::Right => first_right_pos == Some(pos),
                        StickyEdge::Natural => false,
                    };
                    let group_x_range =
                        group_bounds.map(|g| (f32::from(g.left()), f32::from(g.right())));
                    let (u_start, u_end) = compute_stuck_underline_span(
                        placement.edge,
                        placement.x,
                        f32::from(nat.size.width),
                        group_x_range,
                        left_rail_right_opt,
                        right_rail_left_opt,
                        is_innermost,
                    );
                    let underline_bottom =
                        group_bounds.map(|g| g.bottom()).unwrap_or(bounds.bottom());
                    let underline_bounds = gpui_kit::Bounds::new(
                        gpui_kit::point(px(u_start), underline_bottom - px(2.0)),
                        gpui_kit::size(px((u_end - u_start).max(0.0)), px(2.0)),
                    );
                    stuck_underlines.push((underline_bounds, item.accent));
                }
            }
        });
        drop(group_bounds_snapshot);

        Some(StickyWorkspaceTagsPrepaint {
            viewport_bounds: bounds,
            left_rail,
            right_rail,
            stuck_underlines,
            painted_indices: active_indices,
        })
    }

    fn paint(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        _: gpui_kit::Bounds<gpui_kit::Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(state) = prepaint.as_ref() else {
            return;
        };
        let bounds = state.viewport_bounds;
        let divider_v_inset = px(6.0);
        let divider_height = (bounds.size.height - divider_v_inset * 2.0).max(px(0.0));
        window.with_content_mask(Some(gpui_kit::ContentMask { bounds }), |window| {
            if let Some(rail) = state.left_rail {
                window.paint_quad(gpui_kit::fill(rail, self.backdrop_color));
                if divider_height > px(0.0) && rail.right() < bounds.right() {
                    let divider = gpui_kit::Bounds::new(
                        gpui_kit::point(rail.right() - px(1.0), bounds.origin.y + divider_v_inset),
                        gpui_kit::size(px(1.0), divider_height),
                    );
                    window.paint_quad(gpui_kit::fill(divider, self.divider_color));
                }
            }
            if let Some(rail) = state.right_rail {
                window.paint_quad(gpui_kit::fill(rail, self.backdrop_color));
                if divider_height > px(0.0) && rail.left() > bounds.left() {
                    let divider = gpui_kit::Bounds::new(
                        gpui_kit::point(rail.left(), bounds.origin.y + divider_v_inset),
                        gpui_kit::size(px(1.0), divider_height),
                    );
                    window.paint_quad(gpui_kit::fill(divider, self.divider_color));
                }
            }
            for &(underline_bounds, accent) in &state.stuck_underlines {
                window.paint_quad(gpui_kit::fill(underline_bounds, accent));
            }
            for &pill_idx in &state.painted_indices {
                self.pills[pill_idx].element.paint(window, cx);
            }
        });
    }
}

#[cfg(test)]
mod sticky_workspace_pill_tests {
    use super::{
        StickyEdge, StickyPillPlacement, compute_sticky_workspace_pill_xs,
        compute_stuck_underline_span, compute_workspace_pill_jump_scroll_x, px,
        tab_bar_scroll_delta_x,
    };

    #[test]
    fn left_stuck_underline_bridges_rail_gap_when_group_continues_right() {
        // Innermost left-stuck pill whose group tabs continue past left_rail.right() (64.0).
        assert_eq!(
            compute_stuck_underline_span(
                StickyEdge::Left,
                0.0,
                60.0,
                Some((-100.0, 320.0)),
                Some(64.0),
                None,
                true,
            ),
            (0.0, 64.0)
        );
        // Once the group has scrolled completely past the rail, keep underline to pill width.
        assert_eq!(
            compute_stuck_underline_span(
                StickyEdge::Left,
                0.0,
                60.0,
                Some((-400.0, 50.0)),
                Some(64.0),
                None,
                true,
            ),
            (0.0, 60.0)
        );
        // Non-innermost left-stuck pill stays at pill width to preserve gap before next stuck pill.
        assert_eq!(
            compute_stuck_underline_span(
                StickyEdge::Left,
                0.0,
                60.0,
                Some((-100.0, 320.0)),
                Some(128.0),
                None,
                false,
            ),
            (0.0, 60.0)
        );
    }

    #[test]
    fn pills_within_viewport_stay_at_natural_positions() {
        let placements =
            compute_sticky_workspace_pill_xs(&[(10.0, 60.0), (200.0, 70.0)], 0.0, 500.0, 4.0);
        assert_eq!(
            placements,
            vec![
                StickyPillPlacement {
                    x: 10.0,
                    edge: StickyEdge::Natural,
                },
                StickyPillPlacement {
                    x: 200.0,
                    edge: StickyEdge::Natural,
                },
            ]
        );
    }

    #[test]
    fn scrolled_left_and_offscreen_right_pills_stick_to_respective_edges() {
        let placements = compute_sticky_workspace_pill_xs(
            &[(-180.0, 60.0), (120.0, 50.0), (540.0, 70.0)],
            0.0,
            400.0,
            4.0,
        );
        assert_eq!(
            placements,
            vec![
                StickyPillPlacement {
                    x: 0.0,
                    edge: StickyEdge::Left,
                },
                StickyPillPlacement {
                    x: 120.0,
                    edge: StickyEdge::Natural,
                },
                StickyPillPlacement {
                    x: 330.0,
                    edge: StickyEdge::Right,
                },
            ]
        );
    }

    #[test]
    fn multiple_pills_stack_in_order_on_both_left_and_right_edges() {
        let placements = compute_sticky_workspace_pill_xs(
            &[(-400.0, 50.0), (-150.0, 60.0), (520.0, 70.0), (900.0, 80.0)],
            20.0,
            420.0,
            4.0,
        );
        assert_eq!(
            placements,
            vec![
                StickyPillPlacement {
                    x: 20.0,
                    edge: StickyEdge::Left,
                },
                StickyPillPlacement {
                    x: 74.0,
                    edge: StickyEdge::Left,
                },
                StickyPillPlacement {
                    x: 266.0,
                    edge: StickyEdge::Right,
                },
                StickyPillPlacement {
                    x: 340.0,
                    edge: StickyEdge::Right,
                },
            ]
        );
    }

    #[test]
    fn ultra_narrow_viewport_never_panics_or_overlaps() {
        let placements = compute_sticky_workspace_pill_xs(
            &[(0.0, 60.0), (200.0, 60.0), (400.0, 60.0)],
            10.0,
            100.0,
            4.0,
        );
        assert_eq!(placements.len(), 3);
        assert_eq!(placements[0].x, 10.0);
        assert_eq!(placements[1].x, 74.0);
        assert_eq!(placements[2].x, 138.0);
    }

    #[test]
    fn jump_scroll_brings_right_and_left_stuck_workspace_pills_into_view() {
        // Workspace 1 at x=100 (w=80), Workspace 2 offscreen right at x=1800 (w=80).
        // Viewport: left=100, width=500; total content=2500; current scroll=0.
        let next_x = compute_workspace_pill_jump_scroll_x(
            &[(100.0, 80.0), (1800.0, 80.0)],
            1,
            100.0,
            500.0,
            2500.0,
            0.0,
            4.0,
        )
        .unwrap();
        // Target left for ws 2 is viewport_left (100) + ws1 width (80) + gap (4) = 184.
        // Delta = 184 - 1800 = -1616.
        assert_eq!(next_x, -1616.0);

        // Now scrolled to -1616: ws 1 is offscreen left at 100 - 1616 = -1516.
        // Clicking ws 1 jumps straight back to scroll offset 0.
        let back_x = compute_workspace_pill_jump_scroll_x(
            &[(-1516.0, 80.0), (184.0, 80.0)],
            0,
            100.0,
            500.0,
            2500.0,
            -1616.0,
            4.0,
        )
        .unwrap();
        assert_eq!(back_x, 0.0);
    }

    #[test]
    fn tab_bar_scroll_delta_maps_vertical_wheel_for_pixels_and_lines() {
        let lh = px(20.0);
        // Vertical pixel scroll maps to horizontal delta in both modes.
        assert_eq!(
            tab_bar_scroll_delta_x(
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.0), px(-48.0))),
                lh,
                true,
            ),
            Some(px(-48.0))
        );
        // Horizontal pixel scroll is ignored in vertical-fallback mode (handled natively),
        // but forwarded on sticky pill overlays.
        assert_eq!(
            tab_bar_scroll_delta_x(
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(-30.0), px(0.0))),
                lh,
                true,
            ),
            None
        );
        assert_eq!(
            tab_bar_scroll_delta_x(
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(-30.0), px(0.0))),
                lh,
                false,
            ),
            Some(px(-30.0))
        );
        // Vertical line scroll maps to horizontal delta.
        assert_eq!(
            tab_bar_scroll_delta_x(
                gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -3.0)),
                lh,
                true,
            ),
            Some(px(-60.0))
        );
    }
}

use std::rc::Rc;

use githunk_ui::ui::titlebar::{
    TitleBarCallbacks, TitleBarProps, TitleBarTabGroup, TitleBarTabItem, TitleBarWorkspaceGroup,
    render as render_shared_titlebar,
};

use super::*;

impl AppShell {
    pub(crate) fn resolve_repo_tab_identity<'a>(
        &'a self,
        repo: &'a RepoTab,
    ) -> (&'a Path, Option<&'a str>) {
        let entry = self.tab_state.workspaces.repo_entry(&repo.session_id);
        debug_assert!(
            !repo.session_confirmed || entry.is_some(),
            "open repository tab {} (session_id={}, root={}) must be registered in WorkspaceStore",
            repo.id,
            repo.session_id,
            repo.root_repo_path.display()
        );
        if let Some(entry) = entry {
            let alias = entry
                .display_name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty());
            return (entry.path.as_path(), alias);
        }
        (repo.root_repo_path.as_path(), None)
    }

    #[inline(never)]
    pub(crate) fn render_titlebar(
        &mut self,
        active: Option<AppTabId>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = self.titlebar_view.clone();
        view.update(cx, |view, _| view.set_active(active));
        div()
            .w_full()
            .h_10()
            .flex_shrink_0()
            .child(view)
            .into_any_element()
    }

    pub(crate) fn build_titlebar_props_and_callbacks(
        &mut self,
        active: Option<AppTabId>,
        cx: &mut Context<Self>,
    ) -> (TitleBarProps, TitleBarCallbacks) {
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

        let default_origin = self.default_origin();
        let vertical_tabs = self
            .settings_form
            .settings
            .dock
            .tab_bar_placement
            .is_vertical();
        let scrollable_tabs: Vec<(TitleBarTabItem, Option<String>)> = self
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| {
                !matches!(tab.id, AppTabId::Hub | AppTabId::Plugin(_))
                    && !(vertical_tabs && tab.id == AppTabId::Settings)
            })
            .map(|(index, tab)| {
                if let Some(repository) = &tab.repository {
                    let repo = repository.read(cx);
                    let (root_path, alias) = self.resolve_repo_tab_identity(repo);
                    let name = alias.map(str::to_owned).unwrap_or_else(|| {
                        repository_tab_label_for_path(root_path, &duplicate_repository_names)
                    });
                    let session_id = repo.session_id.clone();
                    let origin_icon = self.plugins.origin_tab_icon(&repo.origin);
                    let (remote_badge, remote_icon_path, remote_icon_tooltip) =
                        if let Some((icon_path, tooltip)) = origin_icon {
                            (None, Some(gpui_kit::SharedString::from(icon_path)), tooltip)
                        } else if repo.origin == default_origin && !repo.origin.is_demo() {
                            (None, None, None)
                        } else {
                            (repo.origin.short_badge_label(), None, None)
                        };
                    let display_path = self.plugins.origin_display_path(&repo.origin);
                    let is_url_path = display_path
                        .as_deref()
                        .is_some_and(|p| p.starts_with("http://") || p.starts_with("https://"));
                    let can_open_external = self.host.capabilities().can_open_in_external_app
                        && self
                            .capabilities_for_origin(&repo.origin)
                            .supports_local_filesystem;
                    let current_workspace_id = self
                        .tab_state
                        .workspaces
                        .workspace_for_repo_id(&session_id)
                        .map(|ws| ws.id.clone());
                    (
                        TitleBarTabItem {
                            index,
                            id: tab.id,
                            name,
                            icon: None,
                            path: Some(root_path.to_path_buf()),
                            display_path,
                            can_open_external,
                            is_url_path,
                            current_workspace_id,
                            remote_badge,
                            remote_icon_path,
                            remote_icon_tooltip,
                        },
                        Some(session_id),
                    )
                } else {
                    let (name, icon) = match tab.id {
                        AppTabId::Hub => (t!("hub.tab").to_string(), None),
                        AppTabId::Settings => (t!("settings.title").to_string(), None),
                        AppTabId::Plugin(id) if id == detached_diff::COMPARE_TAB_PLUGIN_ID => (
                            t!("compare.window_title").to_string(),
                            Some(AssetIconName::Columns2),
                        ),
                        AppTabId::Plugin(id) => {
                            let name = self
                                .plugins
                                .get(id)
                                .map(|p| p.display_name())
                                .unwrap_or_else(|| id.to_owned());
                            let icon = self
                                .plugin_views_for_slot(crate::plugin::ViewSlot::NavigationPage)
                                .into_iter()
                                .find(|v| v.plugin_id == id)
                                .map(|v| v.icon);
                            (name, icon)
                        }
                        AppTabId::Repository(_) => unreachable!(),
                    };
                    (
                        TitleBarTabItem {
                            index,
                            id: tab.id,
                            name,
                            icon,
                            path: None,
                            display_path: None,
                            can_open_external: false,
                            is_url_path: false,
                            current_workspace_id: None,
                            remote_badge: None,
                            remote_icon_path: None,
                            remote_icon_tooltip: None,
                        },
                        None,
                    )
                }
            })
            .collect();

        let total_tabs = scrollable_tabs.len();
        let last_tab_id = scrollable_tabs.last().map(|(tab, _)| tab.id);
        let workspaces_slice = self.tab_state.workspaces.workspaces();
        let should_group_tabs = self.tab_state.workspaces.should_group()
            && self.settings_form.settings.tab_bar_display_mode
                == TabBarDisplayMode::WorkspaceGroups;

        let mut groups: Vec<TitleBarTabGroup> = Vec::new();
        if should_group_tabs {
            let mut remaining = scrollable_tabs;
            for ws in workspaces_slice {
                let mut grouped_for_ws = Vec::new();
                let mut next_remaining = Vec::new();
                for (tab, session_id) in remaining {
                    let belongs = session_id
                        .as_deref()
                        .and_then(|rid| self.tab_state.workspaces.workspace_for_repo_id(rid))
                        .is_some_and(|found| found.id == ws.id);
                    if belongs {
                        grouped_for_ws.push(tab);
                    } else {
                        next_remaining.push((tab, session_id));
                    }
                }
                remaining = next_remaining;
                if !grouped_for_ws.is_empty() {
                    groups.push(TitleBarTabGroup {
                        workspace: Some(TitleBarWorkspaceGroup {
                            id: ws.id.clone(),
                            name: ws.name.clone(),
                            color: ws.color,
                            collapsed: ws.collapsed_in_tabbar,
                        }),
                        tabs: grouped_for_ws,
                    });
                }
            }
            if !remaining.is_empty() {
                groups.push(TitleBarTabGroup {
                    workspace: None,
                    tabs: remaining.into_iter().map(|(tab, _)| tab).collect(),
                });
            }
        } else {
            groups.push(TitleBarTabGroup {
                workspace: None,
                tabs: scrollable_tabs.into_iter().map(|(tab, _)| tab).collect(),
            });
        }

        let ws_list: Rc<[(String, String)]> = if workspaces_slice.is_empty() {
            Rc::from([])
        } else {
            Rc::from(
                workspaces_slice
                    .iter()
                    .map(|ws| (ws.id.clone(), ws.name.clone()))
                    .collect::<Vec<_>>(),
            )
        };

        let props = TitleBarProps {
            active,
            groups,
            total_tabs,
            last_tab_id,
            workspaces: ws_list,
            tab_bar_scroll: self.tab_state.tab_bar_scroll.clone(),
            tab_drag_indicator: self.tab_state.tab_drag_indicator,
            pending_scroll_target: self.tab_state.pending_tab_bar_scroll.take(),
            show_tab_mode_toggle: self.tab_state.workspaces.should_group(),
            tab_mode_grouped: self.settings_form.settings.tab_bar_display_mode
                == TabBarDisplayMode::WorkspaceGroups,
            layout_control: Some(self.render_header_layout_control(cx)),
        };

        let app = cx.weak_entity();
        let callbacks = TitleBarCallbacks {
            on_open_hub: {
                let app = app.clone();
                Rc::new(move |_, cx| {
                    app.update(cx, |app, cx| app.open_hub(cx)).ok();
                })
            },
            on_open_command_palette: {
                let app = app.clone();
                Rc::new(move |window, cx| {
                    app.update(cx, |app, cx| app.open_command_palette(window, cx))
                        .ok();
                })
            },
            on_open_compare: Some({
                let app = app.clone();
                Rc::new(move |window, cx| {
                    app.update(cx, |app, cx| app.open_scratch_compare(window, cx))
                        .ok();
                })
            }),
            on_open_settings: {
                let app = app.clone();
                Rc::new(move |_, cx| {
                    app.update(cx, |app, cx| app.open_settings(cx)).ok();
                })
            },
            on_toggle_tab_mode: Some({
                let app = app.clone();
                Rc::new(move |_, cx| {
                    app.update(cx, |app, cx| app.toggle_tab_bar_display_mode(cx))
                        .ok();
                })
            }),
            on_scroll_notify: {
                let app = app.clone();
                Rc::new(move |cx| {
                    app.update(cx, |_, cx| cx.notify()).ok();
                })
            },
            on_activate_tab: {
                let app = app.clone();
                Rc::new(move |index, _, cx| {
                    app.update(cx, |app, cx| app.activate_app_tab(index, cx))
                        .ok();
                })
            },
            on_close_tab: {
                let app = app.clone();
                Rc::new(move |index, window, cx| {
                    app.update(cx, |app, cx| app.request_close_tab(index, window, cx))
                        .ok();
                })
            },
            on_close_other_tabs: {
                let app = app.clone();
                Rc::new(move |id, window, cx| {
                    app.update(cx, |app, cx| app.request_close_other_tabs(id, window, cx))
                        .ok();
                })
            },
            on_close_tabs_to_right: {
                let app = app.clone();
                Rc::new(move |id, window, cx| {
                    app.update(cx, |app, cx| {
                        app.request_close_tabs_to_right(id, window, cx)
                    })
                    .ok();
                })
            },
            on_close_tabs_to_left: {
                let app = app.clone();
                Rc::new(move |id, window, cx| {
                    app.update(cx, |app, cx| app.request_close_tabs_to_left(id, window, cx))
                        .ok();
                })
            },
            on_close_all_tabs: {
                let app = app.clone();
                Rc::new(move |window, cx| {
                    app.update(cx, |app, cx| app.request_close_all_tabs(window, cx))
                        .ok();
                })
            },
            app_tab_index: {
                let app = app.clone();
                Rc::new(move |id, cx| {
                    app.upgrade()
                        .and_then(|entity| entity.read(cx).app_tab_index(id))
                })
            },
            current_drag_indicator: {
                let app = app.clone();
                Rc::new(move |cx| {
                    app.upgrade()
                        .and_then(|entity| entity.read(cx).tab_state.tab_drag_indicator)
                })
            },
            on_set_drag_indicator: {
                let app = app.clone();
                Rc::new(move |indicator, cx| {
                    app.update(cx, |app, cx| {
                        app.tab_state.tab_drag_indicator = indicator;
                        cx.notify();
                    })
                    .ok();
                })
            },
            on_drag_auto_scroll: {
                let app = app.clone();
                Rc::new(move |position, bounds, cx| {
                    app.update(cx, |app, cx| {
                        app.update_app_tab_drag_auto_scroll(position, bounds, cx);
                    })
                    .ok();
                })
            },
            on_drop_tab: {
                let app = app.clone();
                Rc::new(move |dragged, target, _, cx| {
                    app.update(cx, |app, cx| app.drop_app_tab(dragged, target, cx))
                        .ok();
                })
            },
            on_drop_tab_at_indicator: {
                let app = app.clone();
                Rc::new(move |dragged, _, cx| {
                    app.update(cx, |app, cx| app.drop_app_tab_at_indicator(dragged, cx))
                        .ok();
                })
            },
            on_rename_repo: Some({
                let app = app.clone();
                Rc::new(move |path, window, cx| {
                    app.update(cx, |app, cx| {
                        app.open_rename_repository_dialog(path, window, cx);
                    })
                    .ok();
                })
            }),
            on_append_open_with_menu: Some({
                let app = app.clone();
                Rc::new(move |menu, path, window, cx| {
                    AppShell::append_open_with_menu_for_path(
                        app.clone(),
                        menu,
                        path,
                        false,
                        window,
                        cx,
                    )
                })
            }),
            on_assign_repo_workspace: Some({
                let app = app.clone();
                Rc::new(move |path, ws_id, cx| {
                    app.update(cx, |app, cx| {
                        app.assign_repo_to_workspace(&path, ws_id.as_deref(), cx);
                    })
                    .ok();
                })
            }),
            on_toggle_workspace_collapsed: Some({
                let app = app.clone();
                Rc::new(move |ws_id, _, cx| {
                    app.update(cx, |app, cx| {
                        app.toggle_workspace_tabbar_collapsed(&ws_id, cx);
                    })
                    .ok();
                })
            }),
            on_set_workspace_collapsed: Some({
                let app = app.clone();
                Rc::new(move |ws_id, collapsed, scroll_target, cx| {
                    app.update(cx, |app, cx| {
                        app.set_workspace_tabbar_collapsed(&ws_id, collapsed, cx);
                        if let Some(tab_id) = scroll_target {
                            app.tab_state.pending_tab_bar_scroll = Some(tab_id);
                        }
                        cx.notify();
                    })
                    .ok();
                })
            }),
            on_edit_workspace: Some({
                let app = app.clone();
                Rc::new(move |ws_id, window, cx| {
                    app.update(cx, |app, cx| {
                        app.open_edit_workspace_dialog(ws_id, window, cx);
                    })
                    .ok();
                })
            }),
            on_set_workspace_color: Some({
                let app = app.clone();
                Rc::new(move |ws_id, color, cx| {
                    app.update(cx, |app, cx| {
                        app.set_workspace_color(&ws_id, color, cx);
                    })
                    .ok();
                })
            }),
            on_append_workspace_menu: Some({
                let app = app.clone();
                Rc::new(move |mut menu, ws_id, _window, cx| {
                    let items = app
                        .upgrade()
                        .map(|entity| {
                            entity.read(cx).plugin_context_menu_items(
                                crate::plugin::MenuTarget::WorkspaceItem,
                                cx,
                            )
                        })
                        .unwrap_or_default();
                    for item in items {
                        let app_cmd = app.clone();
                        let command_id = item.id.clone();
                        let target_ws_id = ws_id.clone();
                        menu = menu.item(
                            gpui_kit::component::menu::PopupMenuItem::new(item.label)
                                .icon(item.icon)
                                .on_click(move |_, window, cx| {
                                    app_cmd
                                        .update(cx, |app, cx| {
                                            app.execute_workspace_plugin_command(
                                                &command_id,
                                                target_ws_id.clone(),
                                                window,
                                                cx,
                                            );
                                        })
                                        .ok();
                                }),
                        );
                    }
                    menu
                })
            }),
            on_close_workspace_tabs: Some({
                let app = app.clone();
                Rc::new(move |ws_id, _, cx| {
                    app.update(cx, |app, cx| {
                        app.close_workspace_tabs(&ws_id, cx);
                    })
                    .ok();
                })
            }),
            on_delete_workspace: Some({
                let app = app.clone();
                Rc::new(move |ws_id, _, cx| {
                    app.update(cx, |app, cx| {
                        app.delete_workspace(&ws_id, cx);
                    })
                    .ok();
                })
            }),
        };

        (props, callbacks)
    }

    pub(crate) fn render_header_layout_control(&self, cx: &Context<Self>) -> AnyElement {
        githunk_ui::ui::render_layout_popover_button(
            "titlebar-layout-popover",
            self.layout_control_props(),
            self.layout_control_callbacks(cx),
            cx,
        )
    }

    pub(crate) fn render_header_global_actions(
        &self,
        active: Option<AppTabId>,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let app_search = cx.weak_entity();
        let app_compare = cx.weak_entity();
        let compare_label = t!("compare.titlebar_tooltip").to_string();
        let mut actions = vec![
            Button::new("titlebar-open-compare")
                .icon(Icon::new(AssetIconName::Columns2))
                .ghost()
                .p_0()
                .tooltip(compare_label.clone())
                .accessibility_label(compare_label)
                .on_click(move |_, window, cx| {
                    app_compare
                        .update(cx, |app, cx| app.open_scratch_compare(window, cx))
                        .ok();
                })
                .into_any_element(),
            Button::new("titlebar-command-palette")
                .icon(Icon::new(AssetIconName::Search))
                .ghost()
                .p_0()
                .tooltip(githunk_ui::keymap::format_command_palette_tooltip(cx))
                .accessibility_label(t!("command_palette.title").to_string())
                .on_click(move |_, window, cx| {
                    app_search
                        .update(cx, |app, cx| app.open_command_palette(window, cx))
                        .ok();
                })
                .into_any_element(),
            self.render_header_layout_control(cx),
        ];
        if !self
            .settings_form
            .settings
            .dock
            .tab_bar_placement
            .is_standalone()
        {
            let app_settings = cx.weak_entity();
            let settings_selected = active == Some(AppTabId::Settings);
            let tooltip = if settings_selected {
                t!("layout.close_settings").to_string()
            } else {
                t!("settings.title").to_string()
            };
            actions.push(
                Button::new("titlebar-settings")
                    .ghost()
                    .size_8()
                    .p_0()
                    .when(settings_selected, |btn| btn.secondary().selected(true))
                    .icon(Icon::new(AssetIconName::Settings))
                    .tooltip(tooltip.clone())
                    .accessibility_label(tooltip)
                    .on_click(move |_, _, cx| {
                        app_settings
                            .update(cx, |app, cx| app.toggle_settings(cx))
                            .ok();
                    })
                    .into_any_element(),
            );
        }
        actions
    }

    #[inline(never)]
    pub fn render_titlebar_body(
        &mut self,
        active: Option<AppTabId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (props, callbacks) = self.build_titlebar_props_and_callbacks(active, cx);
        render_shared_titlebar(props, callbacks, window, cx)
    }

    #[inline(never)]
    pub(crate) fn render_vertical_tabs(
        &mut self,
        active: Option<AppTabId>,
        presentation: githunk_ui::ui::titlebar::VerticalTabBarPresentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (props, mut callbacks) = self.build_titlebar_props_and_callbacks(active, cx);
        let app = cx.weak_entity();
        let is_embedded = matches!(
            presentation,
            githunk_ui::ui::titlebar::VerticalTabBarPresentation::EmbeddedPanel
        );
        callbacks.on_open_hub = Rc::new({
            let app = app.clone();
            move |window, cx| {
                app.update(cx, |app, cx| {
                    app.toggle_hub(cx);
                    if is_embedded {
                        app.dismiss_nav_popover_sidebar(window, cx);
                    }
                })
                .ok();
            }
        });
        callbacks.on_open_settings = Rc::new({
            let app = app.clone();
            move |window, cx| {
                app.update(cx, |app, cx| {
                    app.toggle_settings(cx);
                    if is_embedded {
                        app.dismiss_nav_popover_sidebar(window, cx);
                    }
                })
                .ok();
            }
        });
        if is_embedded {
            let orig_activate = Rc::clone(&callbacks.on_activate_tab);
            let app_activate = app.clone();
            callbacks.on_activate_tab = Rc::new(move |index, window, cx| {
                orig_activate(index, window, cx);
                app_activate
                    .update(cx, |app, cx| {
                        app.dismiss_nav_popover_sidebar(window, cx);
                    })
                    .ok();
            });
        }
        let on_close_popover = (is_embedded && self.is_nav_popover_active(cx)).then(|| {
            let app = app.clone();
            Rc::new(move |window: &mut Window, cx: &mut App| {
                app.update(cx, |app, cx| {
                    app.dismiss_nav_popover_sidebar(window, cx);
                })
                .ok();
            }) as githunk_ui::ui::titlebar::TitleBarActionCallback
        });
        let is_standalone = matches!(
            presentation,
            githunk_ui::ui::titlebar::VerticalTabBarPresentation::StandaloneRail { .. }
        );
        let on_hover = is_standalone.then(|| {
            let app = app.clone();
            Rc::new(move |hovered, window: &mut Window, cx: &mut App| {
                app.update(cx, |app, cx| {
                    app.handle_vertical_tab_hover(hovered, window, cx);
                })
                .ok();
            }) as Rc<dyn Fn(bool, &mut Window, &mut App)>
        });
        let on_context_menu_open = is_standalone.then(|| {
            let app = app.clone();
            Rc::new(
                move |window: &mut Window,
                      cx: &mut App|
                      -> githunk_ui::ui::titlebar::TitleBarActionCallback {
                    let token = app
                        .update(cx, |app, cx| {
                            let token = app.allocate_vertical_tab_menu_token();
                            app.handle_vertical_tab_context_menu(true, token, window, cx);
                            token
                        })
                        .ok();
                    let app_dismiss = app.clone();
                    Rc::new(move |window: &mut Window, cx: &mut App| {
                        if let Some(token) = token {
                            app_dismiss
                                .update(cx, |app, cx| {
                                    app.handle_vertical_tab_context_menu(false, token, window, cx);
                                })
                                .ok();
                        }
                    })
                },
            ) as githunk_ui::ui::titlebar::VerticalTabContextMenuOpenCallback
        });
        let vcallbacks = githunk_ui::ui::titlebar::VerticalTabBarCallbacks {
            titlebar: callbacks,
            on_commit_width: Rc::new({
                let app = app.clone();
                move |width, window, cx| {
                    app.update(cx, |app, cx| {
                        app.commit_vertical_tab_bar_width(width, window, cx);
                    })
                    .ok();
                }
            }),
            on_notify: Rc::new({
                let app = app.clone();
                move |cx| {
                    app.update(cx, |_, cx| cx.notify()).ok();
                }
            }),
            on_open_repo_picker: Some(Rc::new(move |window, cx| {
                app.update(cx, |app, cx| app.open_picker(window, cx)).ok();
            })),
            on_close_popover,
            on_hover,
            on_context_menu_open,
        };
        githunk_ui::ui::titlebar::render_vertical_tab_bar(
            props,
            vcallbacks,
            presentation,
            window,
            cx,
        )
    }
}

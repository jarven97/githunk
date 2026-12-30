use super::*;

impl AppShell {
    pub(crate) fn render_hub_header_actions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let app_handle = cx.weak_entity();
        let app_open_picker = app_handle.clone();
        let app_plugin_action = app_handle.clone();
        let app_clone_repo = app_handle.clone();
        let app_init_repo = app_handle.clone();
        let app_create_workspace = app_handle;
        ui::render_hub_action_buttons(
            ui::HubActionButtonsProps {
                busy: self.tab_state.open_busy.is_some(),
                plugin_actions: self
                    .plugins
                    .collect_ui_items(
                        crate::plugin::UiSlot::HubHeader,
                        &self.plugin_read_context(cx),
                    )
                    .into_iter()
                    .map(crate::plugin::ui_item_to_action_item)
                    .collect(),
                open_repo_dropdown_items: self
                    .plugins
                    .collect_ui_items(
                        crate::plugin::UiSlot::HubOpenRepoDropdown,
                        &self.plugin_read_context(cx),
                    )
                    .into_iter()
                    .map(crate::plugin::ui_item_to_action_item)
                    .collect(),
            },
            ui::HubActionButtonsCallbacks {
                on_open_picker: std::rc::Rc::new(move |_, window, cx| {
                    app_open_picker
                        .update(cx, |app, cx| app.open_picker(window, cx))
                        .ok();
                }),
                on_plugin_action: std::rc::Rc::new(move |id, window, cx| {
                    app_plugin_action
                        .update(cx, |app, cx| app.execute_plugin_command(&id, window, cx))
                        .ok();
                }),
                on_clone_repo: std::rc::Rc::new(move |_, window, cx| {
                    app_clone_repo
                        .update(cx, |app, cx| app.open_clone_dialog(window, cx))
                        .ok();
                }),
                on_init_repo: std::rc::Rc::new(move |_, window, cx| {
                    app_init_repo
                        .update(cx, |app, cx| app.open_init_dialog(window, cx))
                        .ok();
                }),
                on_create_workspace: std::rc::Rc::new(move |_, window, cx| {
                    app_create_workspace
                        .update(cx, |app, cx| app.open_create_workspace_dialog(window, cx))
                        .ok();
                }),
            },
        )
    }

    pub(crate) fn render_hub_navigation_rail(&self, cx: &mut Context<Self>) -> AnyElement {
        let views = self.visible_plugin_views_for_slot(crate::plugin::ViewSlot::NavigationPage, cx);
        if views.is_empty() && self.tab_state.hub_section == HubSection::Workspaces {
            return gpui_kit::Empty.into_any_element();
        }
        let colors = cx.theme().colors;
        let locale = rust_i18n::locale();
        let hub_active = self.tab_state.hub_section == HubSection::Workspaces;
        let active_view_id = match self.tab_state.hub_section {
            HubSection::Workspaces => None,
            HubSection::Plugin(raw_id) => views
                .iter()
                .find(|v| v.id == raw_id)
                .or_else(|| views.iter().find(|v| v.plugin_id == raw_id))
                .map(|v| v.id),
        };
        let app_open_hub = cx.weak_entity();
        let hub_label = t!("hub.tab").to_string();

        let mut bar = div()
            .id("hub-navigation-rail")
            .flex_none()
            .w(rems(2.5))
            .h_full()
            .bg(colors.sidebar)
            .border_r_1()
            .border_color(colors.sidebar_border)
            .flex()
            .flex_col()
            .items_center()
            .py_1()
            .gap_1()
            .child(
                div()
                    .relative()
                    .w_full()
                    .h_9()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(hub_active, |slot| {
                        slot.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_1p5()
                                .bottom_1p5()
                                .w(px(2.0))
                                .bg(colors.primary),
                        )
                    })
                    .child(
                        Button::new("hub-nav-workspaces")
                            .icon(Icon::new(AssetIconName::LayoutDashboard).size_4())
                            .ghost()
                            .tooltip(hub_label.clone())
                            .accessibility_label(hub_label)
                            .when(hub_active, |btn| btn.text_color(colors.primary))
                            .when(!hub_active, |btn| btn.text_color(colors.muted_foreground))
                            .on_click(move |_, _, cx| {
                                app_open_hub
                                    .update(cx, |app, cx| app.open_hub_workspaces(cx))
                                    .ok();
                            }),
                    ),
            );

        let (primary_views, footer_views): (Vec<_>, Vec<_>) =
            views.into_iter().partition(|v| v.order < 100);
        let render_nav_item = |view: crate::plugin::ViewContribution| {
            let is_active = active_view_id == Some(view.id);
            let tooltip = view.resolved_title(&locale).to_owned();
            let icon = view.icon;
            let view_id = view.id;
            let app_select = cx.weak_entity();
            div()
                .relative()
                .w_full()
                .h_9()
                .flex()
                .items_center()
                .justify_center()
                .when(is_active, |slot| {
                    slot.child(
                        div()
                            .absolute()
                            .left_0()
                            .top_1p5()
                            .bottom_1p5()
                            .w(px(2.0))
                            .bg(colors.primary),
                    )
                })
                .child(
                    Button::new(SharedString::from(format!("hub-nav:{view_id}")))
                        .icon(Icon::new(icon).size_4())
                        .ghost()
                        .tooltip(tooltip.clone())
                        .accessibility_label(tooltip)
                        .text_color(if is_active {
                            colors.primary
                        } else {
                            colors.muted_foreground
                        })
                        .on_click(move |_, window, cx| {
                            app_select
                                .update(cx, |app, cx| {
                                    app.activate_hub_navigation_view(view_id, window, cx)
                                })
                                .ok();
                        }),
                )
        };

        for view in primary_views {
            bar = bar.child(render_nav_item(view));
        }
        if !footer_views.is_empty() {
            bar = bar.child(div().flex_1()).child(
                div()
                    .w_5()
                    .h(px(1.0))
                    .my_0p5()
                    .bg(colors.sidebar_border.opacity(0.8)),
            );
            for view in footer_views {
                bar = bar.child(render_nav_item(view));
            }
        }

        bar.into_any_element()
    }

    #[inline(never)]
    pub(crate) fn render_hub_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let navigation_rail = self.render_hub_navigation_rail(cx);
        let content: AnyElement = if let HubSection::Plugin(view_id) = self.tab_state.hub_section {
            self.render_plugin_navigation_page(view_id, window, cx)
        } else {
            let recent = self.tab_state.workspaces.repository_paths();
            let workspaces_list = self.tab_state.workspaces.workspaces().to_vec();
            let should_group = self.tab_state.workspaces.should_group();
            let grouped = self.tab_state.workspaces.group_repositories(&recent);
            let open_error = self.tab_state.open_error.clone();
            let open_busy = self.tab_state.open_busy.clone();
            let show_header = !self
                .settings_form
                .settings
                .dock
                .tab_bar_placement
                .is_vertical();
            let app_handle = cx.weak_entity();
            let app_open_picker = app_handle.clone();
            let app_plugin_action = app_handle.clone();
            let app_clone_repo = app_handle.clone();
            let app_init_repo = app_handle.clone();

            let app_create_workspace = app_handle.clone();
            let app_refresh_statuses = app_handle.clone();
            let app_open_repo = app_handle.clone();
            let app_toggle_ws = app_handle.clone();
            let app_open_ws_all = app_handle.clone();
            let app_batch_pull_ws = app_handle.clone();
            let app_edit_ws = app_handle.clone();
            let app_delete_ws = app_handle.clone();
            let app_assign_repo = app_handle.clone();
            let app_rename_repo = app_handle.clone();
            let app_remove_repo = app_handle.clone();
            let app_open_in_app = app_handle.clone();
            let app_origin_filter = app_handle.clone();
            let open_in_app_pref = self.settings_form.settings.open_in_app.as_deref();
            let to_hub_app = |app: &githunk_platform::ExternalAppDescriptor| {
                let app_for_icon = app.clone();
                ui::HubExternalApp {
                    id: app.id,
                    label: githunk_ui::ui::external_apps::display_label(app),
                    render_icon: std::rc::Rc::new(move |size| {
                        githunk_ui::ui::external_apps::render_app_icon(&app_for_icon, size)
                    }),
                }
            };
            let (preferred_open_in_app, installed_open_in_apps): (
                Option<ui::HubExternalApp>,
                std::rc::Rc<[ui::HubExternalApp]>,
            ) = if self.host.capabilities().can_open_in_external_app {
                let snapshot = self.host.external_apps_snapshot(open_in_app_pref, false);
                let preferred = snapshot.selected.as_ref().map(to_hub_app);
                let installed: std::rc::Rc<[ui::HubExternalApp]> = snapshot
                    .installed
                    .iter()
                    .map(to_hub_app)
                    .collect::<Vec<_>>()
                    .into();
                (preferred, installed)
            } else {
                (None, Vec::new().into())
            };
            let display_names = self.tab_state.workspaces.display_names_map();
            let mut repo_statuses: HashMap<PathBuf, ui::HubRepoBadgeState> = self
                .tab_state
                .hub_repo_statuses
                .iter()
                .map(|(path, (state, _))| (path.clone(), state.clone()))
                .collect();
            let mut repo_sync_meta: HashMap<PathBuf, ui::HubRepoSyncMeta> = HashMap::new();
            for entry in self.tab_state.workspaces.repositories() {
                let id = entry.id.as_str();
                if self.sync_registry.is_syncing(id) {
                    repo_statuses.insert(entry.path.clone(), ui::HubRepoBadgeState::Loading);
                }
                let last_fetched_at = self.tab_state.workspaces.last_fetched_at(id);
                let last_error = self.sync_registry.last_error(id).map(str::to_owned);
                if last_fetched_at.is_some() || last_error.is_some() {
                    repo_sync_meta.insert(
                        entry.path.clone(),
                        ui::HubRepoSyncMeta {
                            last_fetched_at,
                            last_error,
                        },
                    );
                }
            }
            let mut repo_origin_meta: HashMap<PathBuf, ui::HubRepoOriginMeta> = HashMap::new();
            let mut local_repo_count = 0usize;
            let mut remote_repo_count = 0usize;
            for entry in self.tab_state.workspaces.repositories() {
                let is_remote = entry.origin.is_remote();
                if is_remote {
                    remote_repo_count += 1;
                } else {
                    local_repo_count += 1;
                }
                let connection_state = if is_remote {
                    Some(match self.services.router.connection_state(&entry.origin) {
                        githunk_backend::OriginConnectionState::Connected { .. } => {
                            ui::HubOriginConnectionState::Connected
                        }
                        githunk_backend::OriginConnectionState::Connecting => {
                            ui::HubOriginConnectionState::Connecting
                        }
                        githunk_backend::OriginConnectionState::Error(err) => {
                            ui::HubOriginConnectionState::Error(err)
                        }
                        githunk_backend::OriginConnectionState::Disconnected
                        | githunk_backend::OriginConnectionState::Local => {
                            ui::HubOriginConnectionState::Disconnected
                        }
                    })
                } else {
                    None
                };
                let caps = self.capabilities_for_origin(&entry.origin);
                let display_path = self.plugins.origin_display_path(&entry.origin);
                let web_url = display_path
                    .as_ref()
                    .filter(|p| p.starts_with("http://") || p.starts_with("https://"))
                    .cloned();
                let can_open_external = self.host.capabilities().can_open_in_external_app
                    && caps.supports_local_filesystem;
                let badge_label = (!entry.origin.is_virtual())
                    .then(|| entry.origin.short_badge_label())
                    .flatten();
                repo_origin_meta.insert(
                    entry.path.clone(),
                    ui::HubRepoOriginMeta {
                        is_remote,
                        can_open_external,
                        badge_label,
                        connection_state,
                        display_path,
                        web_url,
                    },
                );
            }
            let has_remote_repos = remote_repo_count > 0;
            let origin_filter = self.tab_state.hub_origin_filter;
            let batch_pull_states = if self.tab_state.hub_batch_pull_states.is_empty() {
                HashMap::new()
            } else {
                self.tab_state.hub_batch_pull_states.clone()
            };
            let pulling_workspaces: HashSet<String> = self
                .tab_state
                .hub_batch_pull_tasks
                .keys()
                .cloned()
                .collect();
            let refreshing_statuses = self.tab_state.hub_status_scan_task.is_some()
                || self.sync_registry.is_any_hub_batch_syncing();
            let has_pending_hub_batch = self.sync_registry.has_pending_hub_batch();
            ui::render_hub(
                ui::HubProps {
                    show_header,
                    recent,
                    display_names,
                    repo_statuses,
                    repo_sync_meta,
                    repo_origin_meta,
                    batch_pull_states,
                    pulling_workspaces,
                    refreshing_statuses,
                    has_pending_hub_batch,
                    workspaces: workspaces_list,
                    should_group,
                    grouped,
                    open_error: open_error.as_deref(),
                    busy_message: open_busy.as_deref(),
                    preferred_open_in_app,
                    installed_open_in_apps,
                    plugin_actions: self
                        .plugins
                        .collect_ui_items(
                            crate::plugin::UiSlot::HubHeader,
                            &self.plugin_read_context(cx),
                        )
                        .into_iter()
                        .map(crate::plugin::ui_item_to_action_item)
                        .collect(),
                    open_repo_dropdown_items: self
                        .plugins
                        .collect_ui_items(
                            crate::plugin::UiSlot::HubOpenRepoDropdown,
                            &self.plugin_read_context(cx),
                        )
                        .into_iter()
                        .map(crate::plugin::ui_item_to_action_item)
                        .collect(),
                    origin_filter,
                    has_remote_repos,
                    local_repo_count,
                    remote_repo_count,
                },
                ui::HubCallbacks {
                    on_open_picker: std::rc::Rc::new(move |_, window, cx| {
                        app_open_picker
                            .update(cx, |app, cx| app.open_picker(window, cx))
                            .ok();
                    }),
                    on_plugin_action: std::rc::Rc::new(move |id, window, cx| {
                        app_plugin_action
                            .update(cx, |app, cx| app.execute_plugin_command(&id, window, cx))
                            .ok();
                    }),
                    on_clone_repo: std::rc::Rc::new(move |_, window, cx| {
                        app_clone_repo
                            .update(cx, |app, cx| app.open_clone_dialog(window, cx))
                            .ok();
                    }),
                    on_init_repo: std::rc::Rc::new(move |_, window, cx| {
                        app_init_repo
                            .update(cx, |app, cx| app.open_init_dialog(window, cx))
                            .ok();
                    }),
                    on_create_workspace: std::rc::Rc::new(move |_, window, cx| {
                        app_create_workspace
                            .update(cx, |app, cx| app.open_create_workspace_dialog(window, cx))
                            .ok();
                    }),
                    on_refresh_statuses: std::rc::Rc::new(move |_, _, cx| {
                        app_refresh_statuses
                            .update(cx, |app, cx| app.refresh_hub_repositories_with_fetch(cx))
                            .ok();
                    }),
                    on_open_repo: std::rc::Rc::new(move |path, _, cx| {
                        app_open_repo
                            .update(cx, |app, cx| {
                                let origin = app
                                    .tab_state
                                    .workspaces
                                    .repositories()
                                    .iter()
                                    .find(|entry| entry.path == path)
                                    .map(|entry| entry.origin.clone())
                                    .unwrap_or_else(|| app.default_origin());
                                app.open_repository_for_origin(origin, path, true, cx);
                            })
                            .ok();
                    }),
                    on_open_in_app: std::rc::Rc::new(move |path, app_id, cx| {
                        app_open_in_app
                            .update(cx, |app, _| {
                                app.open_path_in_app(&path, app_id);
                            })
                            .ok();
                    }),
                    on_open_url: {
                        let app_open_url = app_handle.clone();
                        std::rc::Rc::new(move |url, cx| {
                            app_open_url
                                .update(cx, |app, _| {
                                    if let Err(err) = app.host.open_url(&url) {
                                        log::warn!("Could not open url {url}: {err}");
                                    }
                                })
                                .ok();
                        })
                    },
                    on_toggle_workspace: std::rc::Rc::new(move |ws_id, _, cx| {
                        app_toggle_ws
                            .update(cx, |app, cx| {
                                app.toggle_workspace_home_collapsed(&ws_id, cx)
                            })
                            .ok();
                    }),
                    on_open_workspace_all: std::rc::Rc::new(move |ws_id, _, cx| {
                        app_open_ws_all
                            .update(cx, |app, cx| app.open_workspace_repositories(&ws_id, cx))
                            .ok();
                    }),
                    on_batch_pull_workspace: std::rc::Rc::new(move |ws_id, strategy, _, cx| {
                        app_batch_pull_ws
                            .update(cx, |app, cx| app.batch_pull_workspace(&ws_id, strategy, cx))
                            .ok();
                    }),
                    on_edit_workspace: std::rc::Rc::new(move |ws_id, window, cx| {
                        app_edit_ws
                            .update(cx, |app, cx| {
                                app.open_edit_workspace_dialog(ws_id, window, cx)
                            })
                            .ok();
                    }),
                    on_delete_workspace: std::rc::Rc::new(move |ws_id, _, cx| {
                        app_delete_ws
                            .update(cx, |app, cx| app.delete_workspace(&ws_id, cx))
                            .ok();
                    }),
                    on_assign_repo: std::rc::Rc::new(move |path, ws_id, cx| {
                        app_assign_repo
                            .update(cx, |app, cx| {
                                app.assign_repo_to_workspace(&path, ws_id.as_deref(), cx)
                            })
                            .ok();
                    }),
                    on_rename_repo: std::rc::Rc::new(move |path, window, cx| {
                        app_rename_repo
                            .update(cx, |app, cx| {
                                app.open_rename_repository_dialog(path, window, cx)
                            })
                            .ok();
                    }),
                    on_remove_repo: std::rc::Rc::new(move |path, cx| {
                        app_remove_repo
                            .update(cx, |app, cx| app.remove_repository_from_hub(&path, cx))
                            .ok();
                    }),
                    on_origin_filter_change: std::rc::Rc::new(move |filter, _, cx| {
                        app_origin_filter
                            .update(cx, |app, cx| {
                                app.tab_state.hub_origin_filter = filter;
                                cx.notify();
                            })
                            .ok();
                    }),
                },
                cx,
            )
        };

        div()
            .id("hub-shell")
            .flex()
            .flex_row()
            .flex_1()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .child(navigation_rail)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .child(content),
            )
            .into_any_element()
    }

    #[inline(never)]
    pub(crate) fn render_repository_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_tab = self.active_tab();
        let sidebar_collapsed = active_tab
            .as_ref()
            .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
        let nav_popover_open = self.is_nav_popover_active(cx);
        let dock = self.workspace_dock.clone();
        let popover_animating = sidebar_collapsed && dock.is_popover_rendered();
        let sidebar_visible = !sidebar_collapsed || nav_popover_open || popover_animating;
        let sidebar_view = self.sidebar_view.clone();
        let app_weak = cx.weak_entity();
        let rail_host = self.sidebar_host.clone();
        let active_panel = self.active_sidebar_panel;
        let show_repo_files = sidebar_visible && active_panel == settings::SidebarPanel::FileTree;
        let repo_files = if show_repo_files {
            active_tab
                .as_ref()
                .map(|t| t.read(cx).repo_files_arc())
                .unwrap_or_else(|| Arc::from([]))
        } else {
            Arc::from([])
        };
        let repo_status_maps = if show_repo_files {
            self.ensure_repo_files_status_maps(cx)
        } else {
            Arc::default()
        };
        let repo_all_expanded = self.file_tree_diff.repo_files_all_expanded;
        let repo_tree = self.file_tree_diff.repo_file_tree.clone();
        let repo_search_input = self.search_inputs.repo_files_search_input.clone();
        let repo_search_options = self.search_inputs.repo_files_search_options;
        let repo_search_error = self.search_inputs.repo_files_search_error.clone();
        let repo_view = self.file_tree_diff.repo_file_tree_view;
        let repo_files_loading = active_tab
            .as_ref()
            .is_some_and(|t| t.read(cx).repo_files_loading());
        let repo_busy = active_tab.as_ref().is_some_and(|t| {
            let t = t.read(cx);
            t.busy.is_some() || t.repo_files_loading()
        });
        let repo_app = app_weak.clone();
        self.sanitize_active_plugin_sidebar_view(cx);
        let activity_items = self.build_activity_bar_items(cx);
        let activity_drag_indicator = self.activity_bar_drag_indicator.clone();
        let active_plugin_sidebar = if sidebar_visible {
            self.active_plugin_sidebar_view
                .as_deref()
                .and_then(|view_id| {
                    let contribution = self
                        .visible_plugin_views_for_slot(crate::plugin::ViewSlot::SidebarSection, cx)
                        .into_iter()
                        .find(|v| v.id == view_id)?;
                    let read_ctx = self.plugin_read_context_for(contribution.plugin_id, cx);
                    Some(contribution.render_isolated(&read_ctx, window, cx))
                })
        } else {
            None
        };
        let active_app_tab = self.active_app_tab().map(|tab| tab.id);
        let embedded_tabs_panel = (sidebar_visible
            && active_plugin_sidebar.is_none()
            && self
                .settings_form
                .settings
                .dock
                .tab_bar_placement
                .is_embedded()
            && active_panel == settings::SidebarPanel::Tabs)
            .then(|| {
                self.render_vertical_tabs(
                    active_app_tab,
                    githunk_ui::ui::titlebar::VerticalTabBarPresentation::EmbeddedPanel,
                    window,
                    cx,
                )
            });
        let dock_settings_snapshot = self.settings_form.settings.dock.clone();
        dock.render(
            ui::WorkspaceDockRenderProps {
                sidebar_collapsed,
                sidebar_expanded_width: self.sidebar_expanded_width,
                sidebar_panel: active_panel,
                sidebar_placement: dock_settings_snapshot.sidebar_placement,
                nav_popover_open,
                nav_popover_focus_handle: self.nav_popover.focus_handle.clone(),
                embedded_tabs_panel,
                activity_items,
                activity_drag_indicator,
                active_plugin_sidebar,
                log_panel_open: self.bottom_panel.log_panel_open,
                log_panel_minimized: self.bottom_panel.log_panel_minimized,
                inspector_collapsed: self.inspector_collapsed,
                on_notify: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |cx| {
                        app.update(cx, |_, cx| cx.notify()).ok();
                    }
                }),
                on_commit_sidebar_width: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |live, window, cx| {
                        app.update(cx, |app, cx| {
                            app.commit_sidebar_live_width(live, window, cx);
                        })
                        .ok();
                    }
                }),
                on_select_activity_item: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |target, window, cx| {
                        app.update(cx, |app, cx| {
                            app.select_activity_bar_item(target, window, cx);
                        })
                        .ok();
                    }
                }),
                on_dismiss_popover_sidebar: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |window, cx| {
                        app.update(cx, |app, cx| {
                            if !app.has_active_modal_overlay(window, cx) {
                                app.dismiss_nav_popover_sidebar(window, cx);
                            }
                        })
                        .ok();
                    }
                }),
                on_activity_bar_hover: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |hovered, window, cx| {
                        app.update(cx, |app, cx| {
                            app.handle_activity_bar_hover(hovered, window, cx);
                        })
                        .ok();
                    }
                }),
                on_activity_item_hover: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |target, hovered, window, cx| {
                        app.update(cx, |app, cx| {
                            app.handle_activity_item_hover(target, hovered, window, cx);
                        })
                        .ok();
                    }
                }),
                on_activity_drag_hover: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |indicator, cx| {
                        app.update(cx, |app, cx| {
                            if app.activity_bar_drag_indicator != indicator {
                                app.activity_bar_drag_indicator = indicator;
                                cx.notify();
                            }
                        })
                        .ok();
                    }
                }),
                on_reorder_activity_items: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |dragged, target, edge, cx| {
                        app.update(cx, |app, cx| {
                            app.reorder_activity_bar_item(dragged, target, edge, cx);
                        })
                        .ok();
                    }
                }),
                on_sidebar_hover: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |hovered, window, cx| {
                        app.update(cx, |app, cx| {
                            app.handle_sidebar_surface_hover(hovered, window, cx);
                        })
                        .ok();
                    }
                }),
            },
            move |window, cx| {
                if sidebar_visible && active_panel == settings::SidebarPanel::FileTree {
                    ui::render_repo_files(
                        ui::RepoFilesProps {
                            files: &repo_files,
                            status_maps: Arc::clone(&repo_status_maps),
                            all_expanded: repo_all_expanded,
                            tree: repo_tree.clone(),
                            search_input: repo_search_input.clone(),
                            search_options: repo_search_options,
                            search_error: repo_search_error.as_deref(),
                            view: repo_view,
                            busy: repo_busy,
                            refreshing: repo_files_loading,
                        },
                        ui::RepoFilesCallbacks {
                            on_refresh: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |cx| {
                                    app.update(cx, |app, cx| {
                                        if let Some(tab) = app.active_tab() {
                                            app.load_repo_files(tab, cx);
                                        }
                                    })
                                    .ok();
                                }
                            }),
                            on_set_view: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |view, cx| {
                                    app.update(cx, |app, cx| app.set_repo_file_tree_view(view, cx))
                                        .ok();
                                }
                            }),
                            on_set_all_expanded: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |expanded, cx| {
                                    app.update(cx, |app, cx| {
                                        app.set_all_repo_file_items_expanded(expanded, cx)
                                    })
                                    .ok();
                                }
                            }),
                            on_set_search_options: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |options, cx| {
                                    app.update(cx, |app, cx| {
                                        app.set_repo_files_search_options(options, cx)
                                    })
                                    .ok();
                                }
                            }),
                            on_select_file: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |path, cx| {
                                    app.update(cx, |app, cx| app.open_repo_file(path, cx)).ok();
                                }
                            }),
                            on_append_open_with: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |menu, path, window, cx| {
                                    AppShell::append_open_with_menu_for_path(
                                        app.clone(),
                                        menu,
                                        path,
                                        true,
                                        window,
                                        cx,
                                    )
                                }
                            }),
                            on_copy_path: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |path, cx| {
                                    app.update(cx, |app, cx| app.copy_worktree_path(path, cx))
                                        .ok();
                                }
                            }),
                            on_close_popover: nav_popover_open.then(|| {
                                let app = repo_app.clone();
                                std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
                                    app.update(cx, |app, cx| {
                                        app.dismiss_nav_popover_sidebar(window, cx);
                                    })
                                    .ok();
                                })
                                    as std::rc::Rc<dyn Fn(&mut Window, &mut App)>
                            }),
                        },
                        cx,
                    )
                    .into_any_element()
                } else {
                    ui::sidebar::render_collapsed(
                        &sidebar_view,
                        active_tab.clone(),
                        rail_host.clone(),
                        window,
                        cx,
                    )
                    .into_any_element()
                }
            },
            window,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// Regression guard for `gpui 0.3.0` panic at
    /// `text_system/line_layout.rs:745` (`LineLayoutCache::reuse_layouts`
    /// `previous_frame.used_lines` slice out of range).
    ///
    /// Production render modules must not wrap dynamic views in `.cached(...)`
    /// until upstream GPUI fixes `reuse_layouts` bounds / frame invalidation.
    #[test]
    pub(crate) fn production_render_modules_do_not_use_gpui_cached_views() {
        let render_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/shell/render");
        let entries = std::fs::read_dir(&render_dir).expect("read shell/render directory");
        let mut violations = Vec::new();

        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
                continue;
            }
            let content = std::fs::read_to_string(&path).expect("read render module");
            let prod_part = content.split("#[cfg(test)]").next().unwrap_or(&content);
            for (idx, line) in prod_part.lines().enumerate() {
                let trimmed = line.trim_start();
                if trimmed.starts_with("//") {
                    continue;
                }
                if trimmed.contains(".cached(") {
                    violations.push(format!("{}:{}", path.display(), idx + 1));
                }
            }
        }

        assert!(
            violations.is_empty(),
            "Found forbidden `.cached(` in production render modules (triggers gpui 0.3.0 LineLayoutCache::reuse_layouts panic): {violations:?}"
        );
    }

    #[test]
    pub(crate) fn titlebar_and_diff_views_sync_without_notifying_during_render() {
        use std::cell::Cell;
        use std::rc::Rc;

        use gpui_kit::{AppContext, TestAppContext};

        let cx = TestAppContext::single();
        cx.update(|cx| {
            gpui_kit::init(cx);
        });

        let notified = Rc::new(Cell::new(0usize));
        let notified_for_obs = Rc::clone(&notified);

        cx.update(|cx| {
            let titlebar =
                cx.new(|_| super::TitlebarView::new(gpui_kit::WeakEntity::new_invalid()));
            let _sub = cx.observe(&titlebar, move |_, _| {
                notified_for_obs.set(notified_for_obs.get() + 1);
            });
            titlebar.update(cx, |view, _| {
                view.set_active(Some(crate::shell::AppTabId::Hub));
                view.set_active(Some(crate::shell::AppTabId::Settings));
            });
        });

        assert_eq!(
            notified.get(),
            0,
            "TitlebarView::set_active must not call cx.notify() during parent render"
        );
    }

    #[test]
    pub(crate) fn desktop_and_web_hosts_use_cached_unless_a11y() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("resolve workspace root");
        for rel in [
            "apps/desktop/src/drag_drop.rs",
            "apps/web/src/shell_host.rs",
        ] {
            let path = workspace_root.join(rel);
            let content = std::fs::read_to_string(&path).expect("read host source");
            let prod_part = content.split("mod tests {").next().unwrap_or(&content);
            assert!(
                prod_part.contains("cached_unless_a11y("),
                "{rel} must use gpui_kit::base::cached_unless_a11y so screen readers do not lose the main view subtree"
            );
            let raw_cached: Vec<usize> = prod_part
                .lines()
                .enumerate()
                .filter_map(|(idx, line)| {
                    let trimmed = line.trim_start();
                    (!trimmed.starts_with("//") && trimmed.contains(".cached(")).then_some(idx + 1)
                })
                .collect();
            assert!(
                raw_cached.is_empty(),
                "{rel} contains raw `.cached(` at lines {raw_cached:?}; use `cached_unless_a11y` instead"
            );
        }
    }

    #[test]
    pub(crate) fn icon_only_status_bar_buttons_carry_accessibility_labels() {
        let status_bar = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("src/shell/render/status_bar.rs"),
        )
        .expect("read status_bar.rs");
        assert!(
            status_bar.contains(".tooltip(label.clone())")
                && status_bar.contains(".accessibility_label(label)")
                && status_bar
                    .contains(".accessibility_label(t!(\"log_panel.tooltip\").to_string())")
                && status_bar.contains(".accessibility_label(t!(\"zoom.out\").to_string())")
                && status_bar.contains(".accessibility_label(t!(\"zoom.in\").to_string())"),
            "status_bar icon-only buttons must set accessibility_label"
        );
    }
}

use std::rc::Rc;

use githunk_ui::ui::titlebar::{
    TitleBarCallbacks, TitleBarProps, TitleBarTabGroup, TitleBarTabItem, TitleBarWorkspaceGroup,
    render as render_shared_titlebar,
};

use super::*;

impl AppShell {
    fn resolve_repo_tab_identity<'a>(&'a self, repo: &'a RepoTab) -> (&'a Path, Option<&'a str>) {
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
        self.platform_callbacks
            .resolved_titlebar_leading_inset()
            .map(|inset| f32::from(inset).to_bits())
            .hash(&mut h);
        f32::from(window.rem_size()).to_bits().hash(&mut h);
        window.scale_factor().to_bits().hash(&mut h);
        current_ui_zoom(cx).to_bits().hash(&mut h);
        githunk_ui::i18n::current().hash(&mut h);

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
                repo.origin.connection_key().hash(&mut h);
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
        div()
            .w_full()
            .h_10()
            .flex_shrink_0()
            .child(view)
            .into_any_element()
    }

    #[inline(never)]
    pub fn render_titlebar_body(
        &mut self,
        active: Option<AppTabId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
        let scrollable_tabs: Vec<(TitleBarTabItem, Option<String>)> = self
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| !matches!(tab.id, AppTabId::Hub | AppTabId::Activity))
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
                    let name = match tab.id {
                        AppTabId::Hub => t!("hub.tab").to_string(),
                        AppTabId::Settings => t!("settings.title").to_string(),
                        AppTabId::Activity => t!("activity.tab").to_string(),
                        AppTabId::Repository(_) => unreachable!(),
                    };
                    (
                        TitleBarTabItem {
                            index,
                            id: tab.id,
                            name,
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
            titlebar_leading_inset: self.platform_callbacks.resolved_titlebar_leading_inset(),
            window_chrome: self.platform_callbacks.window_chrome,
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
                Rc::new(move |index, _, cx| {
                    app.update(cx, |app, cx| app.close_tab(index, cx)).ok();
                })
            },
            on_close_other_tabs: {
                let app = app.clone();
                Rc::new(move |id, _, cx| {
                    app.update(cx, |app, cx| app.close_other_tabs(id, cx)).ok();
                })
            },
            on_close_tabs_to_right: {
                let app = app.clone();
                Rc::new(move |id, _, cx| {
                    app.update(cx, |app, cx| app.close_tabs_to_right(id, cx))
                        .ok();
                })
            },
            on_close_tabs_to_left: {
                let app = app.clone();
                Rc::new(move |id, _, cx| {
                    app.update(cx, |app, cx| app.close_tabs_to_left(id, cx))
                        .ok();
                })
            },
            on_close_all_tabs: {
                let app = app.clone();
                Rc::new(move |_, cx| {
                    app.update(cx, |app, cx| app.close_all_tabs(cx)).ok();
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
            on_export_workspace_reviews: Some({
                let app = app.clone();
                Rc::new(move |ws_id, window, cx| {
                    app.update(cx, |app, cx| {
                        app.open_multi_repo_review_export_dialog(Some(ws_id), window, cx);
                    })
                    .ok();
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

        render_shared_titlebar(props, callbacks, window, cx)
    }
}

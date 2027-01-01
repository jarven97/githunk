mod diff_center;
mod working_tree_inspector;

use super::*;

type AuthorIdentityBinding = (
    Rc<dyn githunk_plugin_api::AuthorIdentityProvider>,
    Rc<Vec<(String, String)>>,
);

impl AppShell {
    pub fn render_workspace_center(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let _diff_host_lease = self.lease_diff_host(cx);
        let center_view = self
            .active_tab()
            .map(|tab| tab.read(cx).center_view())
            .unwrap_or(CenterView::Graph);
        if center_view != CenterView::FilePreview && self.file_tree_diff.file_preview_editing {
            self.reset_file_preview_edit_state();
        }
        match center_view {
            CenterView::Graph => {
                let Some(tab) = self.active_tab() else {
                    return div().into_any_element();
                };
                let author_filter = ui::author_filter_control(
                    ui::AuthorFilterStore {
                        comboboxes: &mut self.search_inputs.commit_author_filter_comboboxes,
                        subscriptions: &mut self.search_inputs.commit_author_filter_subscriptions,
                        authors: &mut self.search_inputs.commit_author_filter_authors,
                    },
                    cx,
                    window,
                    tab.clone(),
                    |app, scope, values, cx| {
                        app.set_commit_author_filter_for_scope(scope, values, cx);
                    },
                );
                let host_adapter = self.host_adapter.clone();
                let body_view = self.graph_ui.commit_graph_view.clone();
                let scroll_handle = self.graph_ui.commit_graph_scroll.clone();
                let horizontal_scroll = self.graph_ui.commit_graph_horizontal_scroll.clone();
                let column_widths = self.graph_ui.commit_graph_column_widths;
                let column_order = self.graph_ui.commit_graph_column_order;
                let hidden_columns = self.graph_ui.commit_graph_hidden_columns.clone();
                let column_drag_indicator = self.graph_ui.commit_graph_column_drag_indicator;
                let is_resizing =
                    self.graph_ui.commit_graph_resize_origin.is_some() && cx.has_active_drag();
                let commit_search_input = self.search_inputs.commit_search_input.clone();
                let commit_search_open = self.search_inputs.commit_search_open;
                let bisect_banner = self.render_bisect_banner(&tab, cx);
                let scroll_tab = tab.clone();
                let mut graph_callbacks = host_adapter.commit_graph_callbacks();
                let app_for_decorate = cx.weak_entity();
                graph_callbacks.body_host.on_decorate_text =
                    Some(std::rc::Rc::new(move |text, cx| {
                        app_for_decorate
                            .upgrade()
                            .map(|app| app.read(cx).decorate_text(text, cx))
                            .unwrap_or_default()
                    }));
                let app_for_open = cx.weak_entity();
                graph_callbacks.body_host.on_open_url = Some(std::rc::Rc::new(move |url, cx| {
                    if let Some(app) = app_for_open.upgrade()
                        && let Err(err) = app.read(cx).host.open_url(&url)
                    {
                        log::warn!("failed to open autolink url {url}: {err}");
                    }
                }));
                if self.settings_form.settings.graph_show_author_avatars
                    && let Some((service, remotes)) = self.active_author_identity_binding(&tab, cx)
                {
                    graph_callbacks.body_host.author_avatar_resolver = Some(std::rc::Rc::new(
                        move |oid, author_name, author_email, cx| {
                            service
                                .resolve_commit_author(
                                    remotes.as_slice(),
                                    oid,
                                    author_name,
                                    author_email,
                                    cx,
                                )
                                .and_then(|identity| identity.avatar)
                        },
                    ));
                }
                let rendered = ui::render_commit_graph(
                    ui::CommitGraphProps {
                        tab,
                        body_view,
                        scroll_handle,
                        horizontal_scroll,
                        column_widths,
                        column_order,
                        hidden_columns: &hidden_columns,
                        column_drag_indicator,
                        is_resizing,
                        row_height: &mut self.graph_ui.commit_graph_row_height,
                        lane_step: &mut self.graph_ui.commit_graph_lane_step,
                        offset_y: &mut self.graph_ui.commit_graph_offset_y,
                        commit_search_input: &commit_search_input,
                        commit_search_open,
                        highlight_commit_chain: self.settings_form.settings.highlight_commit_chain,
                        author_filter,
                        bisect_banner,
                    },
                    graph_callbacks,
                    window,
                    cx,
                )
                .into_any_element();
                let should_defer_expand = self.graph_ui.commit_graph_offset_y > 0.0 && {
                    let tab_ref = scroll_tab.read(cx);
                    !tab_ref.history_loading()
                        && tab_ref.history_is_truncated()
                        && self.is_commit_graph_near_bottom(
                            tab_ref,
                            self.graph_ui.commit_graph_offset_y,
                        )
                };
                if should_defer_expand {
                    let app = cx.weak_entity();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.maybe_expand_history_for_scroll(cx);
                        })
                        .ok();
                    });
                }
                rendered
            }
            CenterView::Diff => {
                let Some(tab) = self.active_tab() else {
                    return div().into_any_element();
                };
                let target = tab.read(cx).active_diff_target();
                let is_working_tree = matches!(target, Some(ActiveDiff::WorkingTree { .. }));
                let change = match target.as_ref() {
                    Some(ActiveDiff::WorkingTree { .. }) => tab.read(cx).selected_change().cloned(),
                    _ => None,
                };
                let (tab_id, active_diff, worktree) = {
                    let tab_ref = tab.read(cx);
                    let active_diff = match target.as_ref() {
                        Some(ActiveDiff::Comparison { .. }) => tab_ref.comparison_diff().cloned(),
                        _ => tab_ref.diff().cloned(),
                    };
                    (tab_ref.id, active_diff, tab_ref.active_worktree.clone())
                };
                let diff_state =
                    if let Some((multi_state, _)) = self.peek_active_multi_file_diff(cx) {
                        multi_state
                    } else {
                        match target.as_ref() {
                            Some(ActiveDiff::Comparison { comparison, path }) => {
                                self.comparison_diff_state(&tab, *comparison, path, cx)
                            }
                            _ => self.diff_state(&tab, cx),
                        }
                    };
                let change_is_conflict = change.as_ref().is_some_and(|c| c.is_conflict());
                let is_submodule_diff = active_diff.as_ref().is_some_and(|d| d.submodule.is_some());
                let is_text_conflict = is_working_tree && change_is_conflict && !is_submodule_diff;
                if is_text_conflict && let Some(diff) = active_diff.as_ref() {
                    self.sync_conflict_editor_state(tab_id, &worktree, diff, window, cx);
                }
                let conflict_result_textarea =
                    is_text_conflict.then(|| self.ensure_conflict_result_textarea(window, cx));
                let search_left = self.search_inputs.diff_search_left_input.clone();
                let search_right = self.search_inputs.diff_search_right_input.clone();
                let editor_search = self.search_inputs.editor_search_input.clone();
                let tab_id = tab.read(cx).id;
                let view = self.file_tree_diff.diff_center_view.clone();
                view.update(cx, |view, cx| {
                    view.sync(
                        tab_id,
                        diff_state,
                        conflict_result_textarea,
                        search_left,
                        search_right,
                        editor_search,
                        cx,
                    );
                });
                div().size_full().child(view).into_any_element()
            }
            CenterView::FilePreview => {
                let Some(tab) = self.active_tab() else {
                    return div().into_any_element();
                };
                let preview_editor = self.sync_file_preview_editor_state(window, cx);
                let diff_state = self.file_tree_diff.empty_diff_state.clone();
                let search_left = self.search_inputs.diff_search_left_input.clone();
                let search_right = self.search_inputs.diff_search_right_input.clone();
                let editor_search = self.search_inputs.editor_search_input.clone();
                let tab_id = tab.read(cx).id;
                let view = self.file_tree_diff.diff_center_view.clone();
                view.update(cx, |view, cx| {
                    view.sync(
                        tab_id,
                        diff_state,
                        preview_editor,
                        search_left,
                        search_right,
                        editor_search,
                        cx,
                    );
                });
                div().size_full().child(view).into_any_element()
            }
            CenterView::PluginView => {
                let Some(tab_id) = self.active_tab().map(|tab| tab.read(cx).id) else {
                    return div().into_any_element();
                };
                let renderer = self
                    .file_tree_diff
                    .active_plugin_center_view
                    .as_ref()
                    .filter(|active| active.tab_id == tab_id)
                    .map(|active| std::rc::Rc::clone(&active.render));
                match renderer {
                    Some(render) => render(window, cx),
                    None => div().into_any_element(),
                }
            }
        }
    }

    fn active_author_identity_binding(
        &self,
        tab: &Entity<RepoTab>,
        cx: &Context<Self>,
    ) -> Option<AuthorIdentityBinding> {
        let service = self
            .plugins
            .services()
            .get::<githunk_plugin_api::AuthorIdentityServiceKey>()?;
        let remotes: Vec<(String, String)> = tab
            .read(cx)
            .snapshot
            .as_ref()?
            .remotes
            .iter()
            .filter_map(|r| {
                let url = if !r.fetch_url.trim().is_empty() {
                    r.fetch_url.as_str()
                } else {
                    r.push_url.as_deref().filter(|s| !s.trim().is_empty())?
                };
                Some((r.name.clone(), url.to_owned()))
            })
            .collect();
        if remotes.is_empty() {
            return None;
        }
        if !self.author_identity_listener_bound.get() {
            let app_weak = cx.weak_entity();
            service.set_update_listener(Some(Rc::new(move |cx| {
                let _ = app_weak.update(cx, |app, cx| {
                    app.graph_ui
                        .commit_graph_view
                        .update(cx, |_, cx| cx.notify());
                });
            })));
            self.author_identity_listener_bound.set(true);
        }
        Some((service, Rc::new(remotes)))
    }

    pub(crate) fn commit_detail_callbacks(&self, cx: &Context<Self>) -> ui::CommitDetailCallbacks {
        let mut callbacks = self.host_adapter.commit_detail_callbacks();
        let app_for_open = cx.weak_entity();
        callbacks.on_open_url = Some(std::rc::Rc::new(move |url, cx| {
            if let Some(app) = app_for_open.upgrade()
                && let Err(err) = app.read(cx).host.open_url(&url)
            {
                log::warn!("failed to open autolink url {url}: {err}");
            }
        }));
        if let Some(tab) = self.active_tab()
            && let Some((service, remotes)) = self.active_author_identity_binding(&tab, cx)
        {
            callbacks.on_resolve_author = Some(std::rc::Rc::new(
                move |oid, author_name, author_email, cx| {
                    let identity = service.resolve_commit_author(
                        remotes.as_slice(),
                        oid,
                        author_name,
                        author_email,
                        cx,
                    )?;
                    Some(ui::CommitAuthorPresentation {
                        login: Some(identity.login),
                        profile_url: identity.profile_url,
                        avatar: identity.avatar,
                    })
                },
            ));
        }
        if let Some(read_service) = self
            .active_tab()
            .and_then(|tab| self.bundle_for_tab(&tab, cx))
            .map(|bundle| Rc::clone(&bundle.read))
        {
            callbacks.on_load_commit_body =
                Some(std::rc::Rc::new(move |context, oid, deliver, cx| {
                    let read_service = Rc::clone(&read_service);
                    cx.spawn(async move |cx| {
                        let loaded = read_service
                            .load_commit_body(context, oid)
                            .await
                            .ok()
                            .flatten();
                        deliver(loaded, cx);
                    })
                    .detach();
                }));
        }
        callbacks
    }

    pub fn render_commit_detail_files_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().size_full().into_any_element();
        };
        let callbacks = self.commit_detail_callbacks(cx);
        ui::render_commit_detail_files_body(
            &tab,
            self.file_tree_diff.commit_file_tree.clone(),
            self.file_tree_diff.comparison_file_tree.clone(),
            Arc::clone(&self.file_tree_diff.commit_files_statuses),
            &callbacks,
            cx,
        )
    }

    pub(crate) fn render_active_commit_detail(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let files_view = self.file_tree_diff.commit_detail_files_view.clone();
        let files_body = div().size_full().child(files_view).into_any_element();
        let mut callbacks = self.commit_detail_callbacks(cx);
        // Pre-compute autolink decorations for visible commit subjects/bodies
        // using `&self` directly (cached per tab/worktree/oids/locale/plugin_rev)
        // so we never re-entrantly read `AppShell` during `render`.
        let (tab_id, worktree, oids) = {
            let tab_ref = tab.read(cx);
            let mut oids: Vec<[u8; 20]> = Vec::new();
            match tab_ref.comparison_target() {
                Some(Comparison::Commits(pair)) => {
                    oids.push(pair.base);
                    oids.push(pair.target);
                }
                Some(Comparison::WorkingTree { oid }) => {
                    oids.push(oid);
                }
                None => {
                    if let Some(oid) = tab_ref.selected_commit() {
                        oids.push(oid);
                    }
                }
            }
            (tab_ref.id, tab_ref.active_worktree.clone(), oids)
        };
        let (plugin_revision, locale) = if let Some(detached) = self.detached_diff_host.as_ref()
            && let Some(parent) = detached.parent.upgrade()
        {
            let p = parent.read(cx);
            (
                p.plugins.lifecycle_revision(),
                p.plugins.current_locale().to_owned(),
            )
        } else {
            (
                self.plugins.lifecycle_revision(),
                self.plugins.current_locale().to_owned(),
            )
        };
        let cached_lines = {
            let cache_ref = self.file_tree_diff.commit_detail_decorations_cache.borrow();
            cache_ref.as_ref().and_then(|c| {
                (c.tab_id == tab_id
                    && c.worktree == worktree
                    && c.oids == oids
                    && c.locale == locale
                    && c.plugin_revision == plugin_revision)
                    .then(|| std::rc::Rc::clone(&c.lines))
            })
        };
        let decorated_lines = if let Some(lines) = cached_lines {
            lines
        } else {
            let mut map: HashMap<String, Vec<crate::plugin::TextDecoration>> = HashMap::new();
            let lines_to_decorate: Vec<String> = {
                let tab_ref = tab.read(cx);
                let mut collected = Vec::new();
                for &oid in &oids {
                    if let Some(commit) = tab_ref.commit_by_oid(oid) {
                        collected.push(commit.subject.as_ref().to_owned());
                        for line in commit.body.trim().lines() {
                            collected.push(line.to_owned());
                        }
                    }
                }
                collected
            };
            for text in lines_to_decorate {
                let decs = self.decorate_text(&text, cx);
                if !decs.is_empty() {
                    map.insert(text, decs);
                }
            }
            let rc = std::rc::Rc::new(map);
            *self
                .file_tree_diff
                .commit_detail_decorations_cache
                .borrow_mut() = Some(CommitDetailDecorationsCache {
                tab_id,
                worktree,
                oids,
                locale,
                plugin_revision,
                lines: std::rc::Rc::clone(&rc),
            });
            rc
        };
        if !decorated_lines.is_empty() {
            callbacks.on_decorate_text = Some(std::rc::Rc::new(move |text, _| {
                decorated_lines.get(text).cloned().unwrap_or_default()
            }));
        }
        let mut plugin_panes: Vec<ui::AccordionPane> = Vec::new();
        let mut extra_plugin_sections: Vec<(gpui_kit::SharedString, AnyElement)> = Vec::new();
        if let Some(detached) = self.detached_diff_host.as_ref()
            && let Some(parent) = detached.parent.upgrade()
        {
            let tab_for_lease = Some(tab.clone());
            let diff_state = self.peek_active_diff_state(cx);
            let blame_file = self.active_loaded_blame_file(cx);
            let code_path = self.active_code_file_path(cx);
            let (panes, extras) = parent.update(cx, |parent, cx| {
                let _lease = parent.diff_host.enter_detached_lease_for_tab(
                    parent,
                    tab_for_lease.as_ref(),
                    diff_state,
                    blame_file,
                    code_path,
                    cx,
                );
                let inspector_views = parent.visible_plugin_views_for_slot(
                    crate::plugin::ViewSlot::InspectorSection,
                    cx,
                );
                let mut panes: Vec<ui::AccordionPane> = Vec::new();
                let mut extras: Vec<(gpui_kit::SharedString, AnyElement)> = Vec::new();
                if !inspector_views.is_empty() {
                    let read_ctx = parent.plugin_read_context(cx);
                    for view in inspector_views {
                        if view.pane_render.is_some() {
                            if let Some(parts) = view.render_pane_isolated(&read_ctx, window, cx) {
                                panes.push(ui::AccordionPane {
                                    id: view.id,
                                    header: parts.header,
                                    body: Some(parts.body),
                                    expanded: parts.expanded,
                                    min_height: parts.min_height,
                                    max_height: None,
                                });
                            }
                        } else {
                            extras.push((
                                gpui_kit::SharedString::from(view.id),
                                view.render_isolated(&read_ctx, window, cx),
                            ));
                        }
                    }
                }
                (panes, extras)
            });
            plugin_panes = panes;
            extra_plugin_sections = extras;
        } else {
            let inspector_views =
                self.visible_plugin_views_for_slot(crate::plugin::ViewSlot::InspectorSection, cx);
            if !inspector_views.is_empty() {
                let _diff_host_lease = self.lease_diff_host(cx);
                let read_ctx = self.plugin_read_context(cx);
                for view in inspector_views {
                    if view.pane_render.is_some() {
                        if let Some(parts) = view.render_pane_isolated(&read_ctx, window, cx) {
                            plugin_panes.push(ui::AccordionPane {
                                id: view.id,
                                header: parts.header,
                                body: Some(parts.body),
                                expanded: parts.expanded,
                                min_height: parts.min_height,
                                max_height: None,
                            });
                        }
                    } else {
                        extra_plugin_sections.push((
                            gpui_kit::SharedString::from(view.id),
                            view.render_isolated(&read_ctx, window, cx),
                        ));
                    }
                }
            }
        }
        ui::render_commit_detail(
            ui::CommitDetailProps {
                tab,
                commit_file_tree: self.file_tree_diff.commit_file_tree.clone(),
                comparison_file_tree: self.file_tree_diff.comparison_file_tree.clone(),
                file_tree_view: self.file_tree_diff.commit_file_tree_view,
                file_statuses: Arc::clone(&self.file_tree_diff.commit_files_statuses),
                all_expanded: self.file_tree_diff.commit_files_all_expanded,
                commits_collapsed: self.file_tree_diff.cd_commits_collapsed,
                files_collapsed: self.file_tree_diff.commit_files_collapsed,
                pane_stack: self.file_tree_diff.cd_pane_stack.clone(),
                plugin_panes,
                extra_plugin_sections,
                files_body_override: Some(files_body),
            },
            callbacks,
            window,
            cx,
        )
        .into_any_element()
    }
}

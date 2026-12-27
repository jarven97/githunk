use super::*;

impl AppShell {
    pub fn render_changed_files_section_body(
        &self,
        section: ui::ChangeSection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let tab_ref = tab.read(cx);
        let changes = tab_ref.changes();
        let busy = tab_ref.busy.is_some();
        let active_op = tab_ref.active_toolbar_op;
        let working_tree_loading = tab_ref.is_working_tree_loading();
        let index = Arc::clone(&self.file_tree_diff.changed_files_index);
        let submodules = tab_ref
            .snapshot
            .as_ref()
            .map(|s| s.submodules.as_slice())
            .unwrap_or(&[]);
        let in_conflict = tab_ref.merge_head().is_some()
            || tab_ref.cherry_pick_head().is_some()
            || tab_ref.revert_head().is_some()
            || tab_ref
                .snapshot
                .as_ref()
                .is_some_and(|s| s.rebase_in_progress)
            || changes.iter().any(|c| c.is_conflict());
        let props = ui::FileTreeProps {
            changes,
            submodules,
            in_conflict,
            index,
            busy,
            staging_all: active_op == Some(state::ActiveToolbarOperation::StageAll),
            unstaging_all: active_op == Some(state::ActiveToolbarOperation::UnstageAll),
            discarding_all: active_op == Some(state::ActiveToolbarOperation::DiscardAll),
            working_tree_loading,
            tree: Some(self.file_tree_diff.file_tree.clone()),
            view: self.file_tree_diff.file_tree_view,
            expanded_tree_items: &self.file_tree_diff.expanded_tree_items,
        };
        let callbacks = self.host_adapter.file_tree_callbacks();
        let tree_state = match section {
            ui::ChangeSection::Unstaged => self.file_tree_diff.unstaged_file_tree.clone(),
            ui::ChangeSection::Staged => self.file_tree_diff.staged_file_tree.clone(),
        };
        ui::render_change_section_body(section, &props, tree_state, &callbacks, cx)
    }

    pub(crate) fn render_merge_status_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum ActiveTransaction {
            Rebase,
            Merge,
            CherryPick,
            Revert,
        }

        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let rebase_in_progress = tab_ref
            .snapshot
            .as_ref()
            .is_some_and(|s| s.rebase_in_progress);
        let tx = if rebase_in_progress {
            ActiveTransaction::Rebase
        } else if tab_ref.merge_head().is_some() {
            ActiveTransaction::Merge
        } else if tab_ref.cherry_pick_head().is_some() {
            ActiveTransaction::CherryPick
        } else if tab_ref.revert_head().is_some() {
            ActiveTransaction::Revert
        } else {
            return None;
        };
        let conflict_count = tab_ref.changes().iter().filter(|c| c.is_conflict()).count();
        let busy = tab_ref.busy.is_some();
        let active_op = tab_ref.active_toolbar_op;
        let colors = cx.theme().colors;
        let accent = if conflict_count > 0 {
            colors.warning
        } else {
            colors.success
        };
        let title = match (tx, conflict_count > 0) {
            (ActiveTransaction::Rebase, true) => {
                t!("conflict.rebase_banner_conflicts", count = conflict_count).to_string()
            }
            (ActiveTransaction::Rebase, false) => t!("conflict.rebase_banner_ready").to_string(),
            (ActiveTransaction::Merge, true) => {
                t!("conflict.merge_banner_conflicts", count = conflict_count).to_string()
            }
            (ActiveTransaction::Merge, false) => t!("conflict.merge_banner_ready").to_string(),
            (ActiveTransaction::CherryPick, true) => t!(
                "conflict.cherry_pick_banner_conflicts",
                count = conflict_count
            )
            .to_string(),
            (ActiveTransaction::CherryPick, false) => {
                t!("conflict.cherry_pick_banner_ready").to_string()
            }
            (ActiveTransaction::Revert, true) => {
                t!("conflict.revert_banner_conflicts", count = conflict_count).to_string()
            }
            (ActiveTransaction::Revert, false) => t!("conflict.revert_banner_ready").to_string(),
        };
        let actions = match tx {
            ActiveTransaction::Rebase => {
                let rebase_tab_abort = tab.clone();
                let rebase_tab_skip = tab.clone();
                let rebase_tab_continue = tab.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("rebase-banner-abort")
                            .label(t!("commit_menu.abort_rebase").to_string())
                            .danger()
                            .compact()
                            .loading(active_op == Some(state::ActiveToolbarOperation::AbortRebase))
                            .disabled(busy)
                            .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                app.abort_rebase(&rebase_tab_abort, cx);
                            })),
                    )
                    .child(
                        Button::new("rebase-banner-skip")
                            .label(t!("rebase.skip_action").to_string())
                            .ghost()
                            .compact()
                            .loading(active_op == Some(state::ActiveToolbarOperation::SkipRebase))
                            .disabled(busy)
                            .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                app.skip_rebase_tab(&rebase_tab_skip, cx);
                            })),
                    )
                    .child(
                        Button::new("rebase-banner-continue")
                            .label(t!("rebase.continue_action").to_string())
                            .primary()
                            .compact()
                            .loading(
                                active_op == Some(state::ActiveToolbarOperation::ContinueRebase),
                            )
                            .disabled(busy || conflict_count > 0)
                            .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                app.continue_rebase_tab(&rebase_tab_continue, cx);
                            })),
                    )
            }
            ActiveTransaction::Merge => div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    Button::new("merge-banner-abort")
                        .label(t!("conflict.abort_merge").to_string())
                        .danger()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::AbortMerge))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                            app.abort_merge(cx);
                        })),
                )
                .child(
                    Button::new("merge-banner-continue")
                        .label(t!("conflict.complete_merge").to_string())
                        .primary()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::ContinueMerge))
                        .disabled(busy || conflict_count > 0)
                        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                            app.continue_merge(cx);
                        })),
                ),
            ActiveTransaction::CherryPick => div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    Button::new("cherry-pick-banner-abort")
                        .label(t!("conflict.abort_cherry_pick").to_string())
                        .danger()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::AbortCherryPick))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                            app.abort_cherry_pick(cx);
                        })),
                )
                .child(
                    Button::new("cherry-pick-banner-continue")
                        .label(t!("conflict.continue_cherry_pick").to_string())
                        .primary()
                        .compact()
                        .loading(
                            active_op == Some(state::ActiveToolbarOperation::ContinueCherryPick),
                        )
                        .disabled(busy || conflict_count > 0)
                        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                            app.continue_cherry_pick(cx);
                        })),
                ),
            ActiveTransaction::Revert => div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    Button::new("revert-banner-abort")
                        .label(t!("conflict.abort_revert").to_string())
                        .danger()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::AbortRevert))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                            app.abort_revert(cx);
                        })),
                )
                .child(
                    Button::new("revert-banner-continue")
                        .label(t!("conflict.continue_revert").to_string())
                        .primary()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::ContinueRevert))
                        .disabled(busy || conflict_count > 0)
                        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                            app.continue_revert(cx);
                        })),
                ),
        };
        Some(
            div()
                .debug_selector(|| "inspector-merge-banner".into())
                .flex_shrink_0()
                .px_3()
                .py_2()
                .flex()
                .flex_col()
                .gap_1p5()
                .bg(accent.opacity(0.08))
                .border_b_1()
                .border_color(colors.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent)
                        .child(
                            Icon::new(AssetIconName::GitMerge)
                                .size_3p5()
                                .text_color(accent),
                        )
                        .child(title),
                )
                .child(actions)
                .into_any_element(),
        )
    }

    pub fn render_workspace_inspector(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let _diff_host_lease = self.lease_diff_host(cx);
        if let Some(tab) = self.active_tab()
            && tab.read(cx).center_view() == CenterView::PluginView
        {
            let tab_id = tab.read(cx).id;
            if let Some(render_inspector) = self
                .file_tree_diff
                .active_plugin_center_view
                .as_ref()
                .filter(|active| active.tab_id == tab_id)
                .and_then(|active| active.inspector.as_ref())
                .cloned()
            {
                return render_inspector(window, cx);
            }
        }
        let active_diff = self
            .active_tab()
            .and_then(|tab| tab.read(cx).active_diff_target());
        match active_diff {
            None if self
                .active_tab()
                .is_some_and(|tab| tab.read(cx).selected_commit().is_some()) =>
            {
                self.render_active_commit_detail(window, cx)
            }
            Some(ActiveDiff::WorkingTree { .. }) | None => {
                self.render_working_tree_inspector(window, cx)
            }
            Some(ActiveDiff::Commit { .. } | ActiveDiff::Comparison { .. }) => {
                self.render_active_commit_detail(window, cx)
            }
        }
    }

    pub(crate) fn to_log_panel_tab(
        tab: &BottomPanelTab,
    ) -> githunk_shell_services::LogPanelTabKind {
        githunk_shell_services::LogPanelTabKind::from_tab_id(tab.id())
    }

    pub(crate) fn from_log_panel_tab(
        tab: githunk_shell_services::LogPanelTabKind,
    ) -> BottomPanelTab {
        BottomPanelTab::from_owned(tab.tab_id())
    }

    pub(crate) fn to_log_panel_drag_side(
        side: DragInsertSide,
    ) -> githunk_shell_services::LogPanelDragSide {
        match side {
            DragInsertSide::Before => githunk_shell_services::LogPanelDragSide::Before,
            DragInsertSide::After => githunk_shell_services::LogPanelDragSide::After,
        }
    }

    pub(crate) fn from_log_panel_drag_side(
        side: githunk_shell_services::LogPanelDragSide,
    ) -> DragInsertSide {
        match side {
            githunk_shell_services::LogPanelDragSide::Before => DragInsertSide::Before,
            githunk_shell_services::LogPanelDragSide::After => DragInsertSide::After,
        }
    }

    pub(crate) fn build_log_panel_callbacks(
        app_weak: WeakEntity<AppShell>,
        host: Arc<dyn githunk_platform::AppHost>,
    ) -> ui::LogPanelCallbacks {
        ui::LogPanelCallbacks {
            on_select_tab: std::rc::Rc::new({
                let app = app_weak.clone();
                move |next, window, cx| {
                    let next = Self::from_log_panel_tab(next);
                    app.update(cx, |app, cx| app.set_bottom_panel_tab(next, window, cx))
                        .ok();
                }
            }),
            on_toggle_minimize: std::rc::Rc::new({
                let app = app_weak.clone();
                move |window, cx| {
                    app.update(cx, |app, cx| app.toggle_log_panel_minimized(window, cx))
                        .ok();
                }
            }),
            on_close: std::rc::Rc::new({
                let app = app_weak.clone();
                move |window, cx| {
                    app.update(cx, |app, cx| app.set_log_panel_open(false, window, cx))
                        .ok();
                }
            }),
            on_new_terminal: std::rc::Rc::new({
                let app = app_weak.clone();
                move |window, cx| {
                    app.update(cx, |app, cx| app.add_terminal_session(window, cx))
                        .ok();
                }
            }),
            on_select_terminal: std::rc::Rc::new({
                let app = app_weak.clone();
                move |index, window, cx| {
                    app.update(cx, |app, cx| app.select_terminal_session(index, window, cx))
                        .ok();
                }
            }),
            on_close_terminal: std::rc::Rc::new({
                let app = app_weak.clone();
                move |index, window, cx| {
                    app.update(cx, |app, cx| app.close_terminal_session(index, window, cx))
                        .ok();
                }
            }),
            on_restart_terminal: std::rc::Rc::new({
                let app = app_weak.clone();
                move |window, cx| {
                    app.update(cx, |app, cx| app.restart_active_terminal(window, cx))
                        .ok();
                }
            }),
            on_clear_terminal: std::rc::Rc::new({
                let app = app_weak.clone();
                move |window, cx| {
                    app.update(cx, |app, cx| app.clear_active_terminal(window, cx))
                        .ok();
                }
            }),
            on_terminal_drag_indicator: std::rc::Rc::new({
                let app = app_weak.clone();
                move |indicator, cx| {
                    let indicator =
                        indicator.map(|(id, side)| (id, Self::from_log_panel_drag_side(side)));
                    app.update(cx, |app, cx| {
                        app.set_terminal_tab_drag_indicator(indicator, cx)
                    })
                    .ok();
                }
            }),
            on_terminal_drag_auto_scroll: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cursor, bounds, cx| {
                    app.update(cx, |app, cx| {
                        app.update_terminal_tab_drag_auto_scroll(cursor, bounds, cx)
                    })
                    .ok();
                }
            }),
            on_terminal_drop: std::rc::Rc::new({
                let app = app_weak.clone();
                move |dragged_id, target_id, cx| {
                    app.update(cx, |app, cx| {
                        app.drop_terminal_session(dragged_id, target_id, cx)
                    })
                    .ok();
                }
            }),
            on_terminal_drop_indicator: std::rc::Rc::new({
                let app = app_weak.clone();
                move |dragged_id, cx| {
                    app.update(cx, |app, cx| {
                        app.drop_terminal_session_at_indicator(dragged_id, cx)
                    })
                    .ok();
                }
            }),
            on_set_repo_log_errors_only: std::rc::Rc::new({
                let app = app_weak.clone();
                move |errors_only, cx| {
                    app.update(cx, |app, cx| {
                        app.bottom_panel.log_panel_errors_only = errors_only;
                        app.ensure_repo_log_loaded(cx);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_toggle_repo_log_entry: std::rc::Rc::new({
                let app = app_weak.clone();
                move |entry_id, cx| {
                    app.update(cx, |app, cx| {
                        if app.bottom_panel.log_panel_expanded_entry == Some(entry_id) {
                            app.bottom_panel.log_panel_expanded_entry = None;
                        } else {
                            app.bottom_panel.log_panel_expanded_entry = Some(entry_id);
                        }
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_clear_repo_log: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.bottom_panel.log_panel_expanded_entry = None;
                        if let Some(svc) =
                            app.plugins
                                .services()
                                .get::<githunk_shell_services::LogPanelRuntimeServiceKey>()
                        {
                            svc.clear_repo_log_cache();
                        }
                        app.ensure_repo_log_loaded(cx);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_refresh_reflog: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| app.ensure_reflog_loaded(true, cx))
                        .ok();
                }
            }),
            on_reflog_action: std::rc::Rc::new({
                let app = app_weak.clone();
                move |oid, action, cx| {
                    app.update(cx, |app, cx| app.recover_reflog_entry(oid, action, cx))
                        .ok();
                }
            }),
            on_set_app_log_filter: std::rc::Rc::new({
                let app = app_weak.clone();
                move |filter, cx| {
                    app.update(cx, |app, cx| {
                        app.bottom_panel.app_log_filter = filter;
                        app.ensure_app_log_loaded(cx);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_clear_app_log: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    githunk_logger::app_log::clear();
                    app.update(cx, |app, cx| {
                        if let Some(svc) =
                            app.plugins
                                .services()
                                .get::<githunk_shell_services::LogPanelRuntimeServiceKey>()
                        {
                            svc.clear_app_log_cache();
                        }
                        app.ensure_app_log_loaded(cx);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_open_dir: std::rc::Rc::new(move |dir| {
                let _ = host.open_path_default(dir);
            }),
        }
    }

    pub fn render_log_panel_list_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let repo_tab = self.active_tab();
        let active_tab = if repo_tab.is_none()
            && (self.bottom_panel.bottom_panel_tab == repo_log_bottom_tab()
                || self.bottom_panel.bottom_panel_tab == reflog_bottom_tab())
        {
            app_log_bottom_tab()
        } else {
            self.bottom_panel.bottom_panel_tab.clone()
        };
        let repo_log_directories = if active_tab == repo_log_bottom_tab() {
            self.active_tab_log_directories(cx)
        } else {
            Vec::new()
        };
        let terminal_tabs_scroll = self.bottom_panel.terminal_tabs_scroll.clone();
        let repo_log_scroll = self.bottom_panel.log_panel_scroll.clone();
        let reflog_scroll = self.bottom_panel.reflog_scroll.clone();
        let app_log_scroll = self.bottom_panel.app_log_scroll.clone();
        let Some(service) = self
            .plugins
            .services()
            .get::<githunk_shell_services::LogPanelRuntimeServiceKey>()
        else {
            return div().size_full().into_any_element();
        };
        let callbacks = Self::build_log_panel_callbacks(cx.weak_entity(), Arc::clone(&self.host));
        service.render_list_body(
            ui::LogPanelProps {
                active_tab: Self::to_log_panel_tab(&active_tab),
                minimized: false,
                has_repo: repo_tab.is_some(),
                plugin_tabs: Vec::new(),
                plugin_body: None,
                terminal: None,
                terminal_tabs: Vec::new(),
                active_terminal_index: 0,
                terminal_tabs_scroll,
                terminal_tab_drag_indicator: None,
                repo_log_directories,
                repo_log_errors_only: self.bottom_panel.log_panel_errors_only,
                repo_log_expanded_entry: self.bottom_panel.log_panel_expanded_entry,
                repo_log_scroll,
                reflog_entries: &self.bottom_panel.reflog_entries,
                reflog_loading: self.bottom_panel.reflog_loading,
                reflog_error: self.bottom_panel.reflog_error.as_deref(),
                reflog_scroll,
                app_log_filter: self.bottom_panel.app_log_filter,
                app_log_scroll,
                cached_list_body: None,
            },
            callbacks,
            cx,
        )
    }

    pub fn render_workspace_log_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let repo_tab = self.active_tab();
        let active_tab = if repo_tab.is_none()
            && (self.bottom_panel.bottom_panel_tab == repo_log_bottom_tab()
                || self.bottom_panel.bottom_panel_tab == reflog_bottom_tab())
        {
            app_log_bottom_tab()
        } else {
            self.bottom_panel.bottom_panel_tab.clone()
        };
        let minimized = self.is_active_log_panel_minimized();
        if !minimized {
            match active_tab.id() {
                githunk_shell_services::LOG_PANEL_REFLOG_TAB_ID => {
                    self.ensure_reflog_loaded(false, cx)
                }
                githunk_shell_services::LOG_PANEL_REPO_LOG_TAB_ID => self.ensure_repo_log_loaded(cx),
                githunk_shell_services::LOG_PANEL_APP_LOG_TAB_ID => self.ensure_app_log_loaded(cx),
                _ => {}
            }
        }
        let locale = rust_i18n::locale();
        let plugin_views =
            self.visible_plugin_views_for_slot(crate::plugin::ViewSlot::BottomPanelTab, cx);
        let plugin_tabs: Vec<githunk_shell_services::LogPanelPluginTab> = plugin_views
            .iter()
            .map(|view| githunk_shell_services::LogPanelPluginTab {
                id: SharedString::from(view.id),
                label: view.resolved_title(&locale).to_owned(),
                icon: view.icon,
            })
            .collect();
        let (terminal_tabs, active_terminal_index, terminal) =
            if !minimized && is_terminal_bottom_tab(&active_tab) {
                self.active_terminal_tabs(cx)
            } else {
                (Vec::new(), 0, None)
            };
        let plugin_body = if !minimized && terminal.is_none() && !is_log_panel_tab(&active_tab) {
            plugin_views
                .iter()
                .find(|view| view.id == active_tab.id())
                .map(|view| {
                    let read_ctx = self.plugin_read_context_for(view.plugin_id, cx);
                    view.render_isolated(&read_ctx, window, cx)
                })
        } else {
            None
        };
        let repo_log_directories = if !minimized && active_tab == repo_log_bottom_tab() {
            self.active_tab_log_directories(cx)
        } else {
            Vec::new()
        };
        let cached_list_body = if !minimized && is_log_panel_tab(&active_tab) {
            self.bottom_panel
                .log_body_view
                .clone()
                .map(|view| div().size_full().child(view).into_any_element())
        } else {
            None
        };
        let terminal_tabs_scroll = self.bottom_panel.terminal_tabs_scroll.clone();
        let terminal_tab_drag_indicator = self.bottom_panel.terminal_tab_drag_indicator;
        let repo_log_scroll = self.bottom_panel.log_panel_scroll.clone();
        let reflog_scroll = self.bottom_panel.reflog_scroll.clone();
        let app_log_scroll = self.bottom_panel.app_log_scroll.clone();
        let Some(service) = self
            .plugins
            .services()
            .get::<githunk_shell_services::LogPanelRuntimeServiceKey>()
        else {
            return div().size_full().into_any_element();
        };
        let callbacks = Self::build_log_panel_callbacks(cx.weak_entity(), Arc::clone(&self.host));
        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .key_context("BottomPanel")
            .child(
                service.render_panel(
                    ui::LogPanelProps {
                        active_tab: Self::to_log_panel_tab(&active_tab),
                        minimized,
                        has_repo: repo_tab.is_some(),
                        plugin_tabs,
                        plugin_body,
                        terminal: terminal
                            .map(|view| div().size_full().child(view).into_any_element()),
                        terminal_tabs,
                        active_terminal_index,
                        terminal_tabs_scroll,
                        terminal_tab_drag_indicator: terminal_tab_drag_indicator
                            .map(|(id, side)| (id, Self::to_log_panel_drag_side(side))),
                        repo_log_directories,
                        repo_log_errors_only: self.bottom_panel.log_panel_errors_only,
                        repo_log_expanded_entry: self.bottom_panel.log_panel_expanded_entry,
                        repo_log_scroll,
                        reflog_entries: &self.bottom_panel.reflog_entries,
                        reflog_loading: self.bottom_panel.reflog_loading,
                        reflog_error: self.bottom_panel.reflog_error.as_deref(),
                        reflog_scroll,
                        app_log_filter: self.bottom_panel.app_log_filter,
                        app_log_scroll,
                        cached_list_body,
                    },
                    callbacks,
                    cx,
                ),
            )
            .into_any_element()
    }
}

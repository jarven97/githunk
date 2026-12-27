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

    pub fn render_workspace_log_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use gpui_kit::TestSupportExt as _;
        use gpui_kit::component::tab::{Tab, TabBar};

        let plugin_views =
            self.visible_plugin_views_for_slot(crate::plugin::ViewSlot::BottomPanelTab, cx);
        if plugin_views.is_empty() {
            return div().size_full().into_any_element();
        }
        let active_ix = plugin_views
            .iter()
            .position(|view| view.id == self.bottom_panel.bottom_panel_tab.id())
            .unwrap_or(0);
        let active_view = &plugin_views[active_ix];
        let minimized = self.is_active_log_panel_minimized();
        let colors = cx.theme().colors;
        let locale = rust_i18n::locale();

        let tab_ids: Vec<BottomPanelTab> = plugin_views
            .iter()
            .map(|view| BottomPanelTab::new(view.id))
            .collect();
        let app_for_tab = cx.weak_entity();
        let tab_bar = TabBar::new("bottom-panel-tabs")
            .segmented()
            .selected_index(active_ix)
            .on_click(move |ix, window, cx| {
                if let Some(next) = tab_ids.get(*ix).cloned() {
                    app_for_tab
                        .update(cx, |app, cx| app.set_bottom_panel_tab(next, window, cx))
                        .ok();
                }
            })
            .children(plugin_views.iter().map(|view| {
                let label = view.resolved_title(&locale).to_owned();
                let selector = view
                    .debug_selector
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("bottom-panel-tab-{}", view.id));
                Tab::new().aria_label(label.clone()).child(
                    div()
                        .debug_selector(move || selector.clone())
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(Icon::new(view.icon).size_3p5())
                        .child(label),
                )
            }));

        let minimize_icon = if minimized {
            AssetIconName::ChevronUp
        } else {
            AssetIconName::ChevronDown
        };
        let minimize_tooltip = if minimized {
            t!("log_panel.restore").to_string()
        } else {
            t!("log_panel.minimize").to_string()
        };
        let app_for_min = cx.weak_entity();
        let app_for_close = cx.weak_entity();

        let header = div()
            .id("log-panel-header")
            .debug_selector(|| "log-panel-header".into())
            .test_support()
            .h_8()
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .when(!minimized, |d| d.border_b_1().border_color(colors.border))
            .bg(colors.sidebar)
            .child(tab_bar)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div().debug_selector(|| "log-panel-minimize".into()).child(
                            Button::new("log-panel-minimize")
                                .icon(Icon::new(minimize_icon).size_3p5())
                                .tooltip(minimize_tooltip)
                                .ghost()
                                .on_click(move |_, window, cx| {
                                    app_for_min
                                        .update(cx, |app, cx| {
                                            app.toggle_log_panel_minimized(window, cx)
                                        })
                                        .ok();
                                }),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "log-panel-close".into()).child(
                            Button::new("log-panel-close")
                                .icon(Icon::new(AssetIconName::X).size_3p5())
                                .tooltip(t!("log_panel.close").to_string())
                                .ghost()
                                .on_click(move |_, window, cx| {
                                    app_for_close
                                        .update(cx, |app, cx| {
                                            app.set_log_panel_open(false, window, cx)
                                        })
                                        .ok();
                                }),
                        ),
                    ),
            );

        let panel_body = (!minimized).then(|| {
            let read_ctx = self.plugin_read_context_for(active_view.plugin_id, cx);
            let body = active_view.render_isolated(&read_ctx, window, cx);
            div()
                .id("log-panel-body")
                .debug_selector(|| "log-panel-body".into())
                .test_support()
                .flex_1()
                .min_h_0()
                .relative()
                .bg(colors.background)
                .child(body)
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .key_context("BottomPanel")
            .child(
                div()
                    .id("log-panel")
                    .debug_selector(|| "log-panel".into())
                    .test_support()
                    .size_full()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .border_t_1()
                    .border_color(colors.border)
                    .bg(colors.background)
                    .child(header)
                    .children(panel_body),
            )
            .into_any_element()
    }
}

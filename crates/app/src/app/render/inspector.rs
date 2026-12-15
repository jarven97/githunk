use super::*;

impl GitHunk {
    pub(crate) fn render_changed_files_section_body(
        &self,
        section: ui::ChangeSection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let tab_ref = tab.read(cx);
        let changes = tab_ref.changes();
        let reviewed_count = tab_ref.reviewed_count();
        let reviewed_paths = tab_ref.viewed_paths();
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
        let app_weak = cx.weak_entity();
        let props = ui::FileTreeProps {
            changes,
            submodules,
            in_conflict,
            index,
            reviewed_paths: Arc::clone(reviewed_paths),
            reviewed_count,
            busy,
            staging_all: active_op == Some(state::ActiveToolbarOperation::StageAll),
            unstaging_all: active_op == Some(state::ActiveToolbarOperation::UnstageAll),
            discarding_all: active_op == Some(state::ActiveToolbarOperation::DiscardAll),
            working_tree_loading,
            tree: self.file_tree_diff.file_tree.clone(),
            view: self.file_tree_diff.file_tree_view,
            expanded_tree_items: &self.file_tree_diff.expanded_tree_items,
        };
        let callbacks = Self::build_changed_files_callbacks(app_weak);
        let tree_state = match section {
            ui::ChangeSection::Unstaged => self.file_tree_diff.unstaged_file_tree.clone(),
            ui::ChangeSection::Staged => self.file_tree_diff.staged_file_tree.clone(),
        };
        ui::render_change_section_body(section, &props, tree_state, &callbacks, cx)
    }

    pub(super) fn build_changed_files_callbacks(
        app_weak: WeakEntity<GitHunk>,
    ) -> ui::FileTreeCallbacks {
        ui::FileTreeCallbacks {
            on_refresh: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| {
                        if let Some(tab) = app.active_tab() {
                            app.refresh_tab_manual(tab, cx);
                        }
                    })
                    .ok();
                }
            }),
            on_set_view: std::rc::Rc::new({
                let app = app_weak.clone();
                move |view, cx| {
                    app.update(cx, |app, cx| app.set_file_tree_view(view, cx))
                        .ok();
                }
            }),
            on_set_all_expanded: std::rc::Rc::new({
                let app = app_weak.clone();
                move |expanded, cx| {
                    app.update(cx, |app, cx| app.set_all_file_items_expanded(expanded, cx))
                        .ok();
                }
            }),
            on_stage_all: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| app.stage_all(cx)).ok();
                }
            }),
            on_unstage_all: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| app.unstage_all(cx)).ok();
                }
            }),
            on_discard_all: std::rc::Rc::new({
                let app = app_weak.clone();
                move |window, cx| {
                    app.update(cx, |app, cx| app.confirm_discard_all(window, cx))
                        .ok();
                }
            }),
            on_stage_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, unstage, cx| {
                    app.update(cx, |app, cx| app.stage_path(path, unstage, cx))
                        .ok();
                }
            }),
            on_stage_dir: std::rc::Rc::new({
                let app = app_weak.clone();
                move |dir, unstage, cx| {
                    app.update(cx, |app, cx| app.stage_directory(dir, unstage, cx))
                        .ok();
                }
            }),
            on_select_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, staged, cx| {
                    app.update(cx, |app, cx| app.select_path(path, staged, cx))
                        .ok();
                }
            }),
            on_discard_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, window, cx| {
                    app.update(cx, |app, cx| app.confirm_discard_path(path, window, cx))
                        .ok();
                }
            }),
            on_stash_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, cx| {
                    app.update(cx, |app, cx| app.stash_path(path, cx)).ok();
                }
            }),
            on_stash_dir: std::rc::Rc::new({
                let app = app_weak.clone();
                move |dir, cx| {
                    app.update(cx, |app, cx| app.stash_directory(dir, cx)).ok();
                }
            }),
            on_ignore_pattern: std::rc::Rc::new({
                let app = app_weak.clone();
                move |pattern, cx| {
                    app.update(cx, |app, cx| app.ignore_path_pattern(pattern, cx))
                        .ok();
                }
            }),
            on_append_open_with: std::rc::Rc::new({
                let app = app_weak.clone();
                move |menu, path, window, cx| {
                    GitHunk::append_open_with_menu_for_path(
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
                let app = app_weak.clone();
                move |path, cx| {
                    app.update(cx, |app, cx| app.copy_worktree_path(path, cx))
                        .ok();
                }
            }),
            on_create_patch: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, staged, cx| {
                    app.update(cx, |app, cx| app.create_patch_for_path(path, staged, cx))
                        .ok();
                }
            }),
            on_delete_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, window, cx| {
                    app.update(cx, |app, cx| app.confirm_delete_path(path, window, cx))
                        .ok();
                }
            }),
            on_resolve_submodule_conflict: std::rc::Rc::new({
                let app = app_weak;
                move |path, resolution, cx| {
                    app.update(cx, |app, cx| {
                        app.resolve_submodule_conflict(path, resolution, cx);
                    })
                    .ok();
                }
            }),
        }
    }

    pub(super) fn render_merge_status_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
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

    pub(crate) fn render_workspace_inspector(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_diff = self
            .active_tab()
            .and_then(|tab| tab.read(cx).active_diff_target());
        match active_diff {
            None if self
                .active_tab()
                .is_some_and(|tab| tab.read(cx).selected_commit().is_some()) =>
            {
                self.render_active_commit_detail(cx)
            }
            Some(ActiveDiff::Worktree { .. }) | None => self.render_working_tree_inspector(cx),
            Some(ActiveDiff::Commit { .. } | ActiveDiff::Comparison { .. }) => {
                self.render_active_commit_detail(cx)
            }
        }
    }

    fn log_panel_list_cache_key(
        &self,
        active_tab: BottomPanelTab,
        repo_log_directories: &[PathBuf],
        cx: &App,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::mem::discriminant(&active_tab).hash(&mut h);
        self.active_tab().is_some().hash(&mut h);
        let bp = &self.bottom_panel;
        match active_tab {
            BottomPanelTab::RepoLog => {
                repo_log_directories.hash(&mut h);
                bp.log_panel_errors_only.hash(&mut h);
                bp.log_panel_expanded_entry.hash(&mut h);
                if let Some(cache) = bp.log_panel_cache.as_ref() {
                    1u8.hash(&mut h);
                    cache.revision.hash(&mut h);
                    cache.has_any_entries.hash(&mut h);
                    cache.filtered.len().hash(&mut h);
                    (Arc::as_ptr(&cache.filtered) as usize).hash(&mut h);
                } else {
                    0u8.hash(&mut h);
                }
            }
            BottomPanelTab::Reflog => {
                bp.reflog_loading.hash(&mut h);
                bp.reflog_error.hash(&mut h);
                bp.reflog_entries.len().hash(&mut h);
                (bp.reflog_entries.as_ptr() as usize).hash(&mut h);
                bp.reflog_loaded_scope.hash(&mut h);
            }
            BottomPanelTab::AppLog => {
                std::mem::discriminant(&bp.app_log_filter).hash(&mut h);
                if let Some(cache) = bp.app_log_cache.as_ref() {
                    1u8.hash(&mut h);
                    cache.revision.hash(&mut h);
                    cache.has_any_entries.hash(&mut h);
                    cache.filtered.len().hash(&mut h);
                    (Arc::as_ptr(&cache.filtered) as usize).hash(&mut h);
                } else {
                    0u8.hash(&mut h);
                }
            }
            BottomPanelTab::Terminal => {}
        }
        let theme = cx.theme();
        std::mem::discriminant(&theme.mode).hash(&mut h);
        theme.colors.primary.h.to_bits().hash(&mut h);
        theme.colors.primary.l.to_bits().hash(&mut h);
        theme.colors.background.l.to_bits().hash(&mut h);
        theme.colors.sidebar.l.to_bits().hash(&mut h);
        crate::i18n::current().hash(&mut h);
        current_ui_zoom(cx).to_bits().hash(&mut h);
        h.finish()
    }

    fn build_log_panel_callbacks(app_weak: WeakEntity<GitHunk>) -> ui::LogPanelCallbacks {
        ui::LogPanelCallbacks {
            on_select_tab: std::rc::Rc::new({
                let app = app_weak.clone();
                move |next, window, cx| {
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
            on_terminal_drag_indicator: std::rc::Rc::new({
                let app = app_weak.clone();
                move |indicator, cx| {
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
                        app.bottom_panel.log_panel_cache = None;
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
            on_clear_app_log: std::rc::Rc::new(move |cx| {
                crate::app_log::clear();
                app_weak
                    .update(cx, |app, cx| {
                        app.bottom_panel.app_log_last_revision = crate::app_log::revision();
                        app.bottom_panel.app_log_cache = None;
                        app.ensure_app_log_loaded(cx);
                        cx.notify();
                    })
                    .ok();
            }),
        }
    }

    pub(crate) fn render_log_panel_list_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let active_tab = self.bottom_panel.bottom_panel_tab;
        let repo_tab = self.active_tab();
        let repo_log_directories = if active_tab == BottomPanelTab::RepoLog {
            self.active_tab_log_directories(cx)
        } else {
            Vec::new()
        };
        let terminal_tabs_scroll = self.bottom_panel.terminal_tabs_scroll.clone();
        let repo_log_scroll = self.bottom_panel.log_panel_scroll.clone();
        let reflog_scroll = self.bottom_panel.reflog_scroll.clone();
        let app_log_scroll = self.bottom_panel.app_log_scroll.clone();
        let callbacks = Self::build_log_panel_callbacks(cx.weak_entity());
        ui::render_log_panel_list_body(
            ui::LogPanelProps {
                active_tab,
                minimized: false,
                repo_tab,
                terminal: None,
                terminal_tabs: Vec::new(),
                active_terminal_index: 0,
                terminal_tabs_scroll,
                terminal_tab_drag_indicator: None,
                repo_log_directories,
                repo_log_errors_only: self.bottom_panel.log_panel_errors_only,
                repo_log_expanded_entry: self.bottom_panel.log_panel_expanded_entry,
                repo_log_scroll,
                repo_log_last_revision: &mut self.bottom_panel.log_panel_last_revision,
                repo_log_cache: &mut self.bottom_panel.log_panel_cache,
                reflog_entries: &self.bottom_panel.reflog_entries,
                reflog_loading: self.bottom_panel.reflog_loading,
                reflog_error: self.bottom_panel.reflog_error.as_deref(),
                reflog_scroll,
                app_log_filter: self.bottom_panel.app_log_filter,
                app_log_scroll,
                app_log_last_revision: &mut self.bottom_panel.app_log_last_revision,
                app_log_cache: &mut self.bottom_panel.app_log_cache,
                cached_list_body: None,
            },
            callbacks,
            cx,
        )
    }

    pub(crate) fn render_workspace_log_panel(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_tab = self.bottom_panel.bottom_panel_tab;
        let repo_tab = self.active_tab();
        let minimized = self.bottom_panel.log_panel_minimized;
        if !minimized {
            match active_tab {
                BottomPanelTab::Reflog => self.ensure_reflog_loaded(false, cx),
                BottomPanelTab::RepoLog => self.ensure_repo_log_loaded(cx),
                BottomPanelTab::AppLog => self.ensure_app_log_loaded(cx),
                BottomPanelTab::Terminal => {}
            }
        }
        let (terminal_tabs, active_terminal_index, terminal) =
            if !minimized && active_tab == BottomPanelTab::Terminal {
                let (tabs, active_index, view) = self.active_terminal_tabs(cx);
                (tabs, active_index, Some(view))
            } else {
                (Vec::new(), 0, None)
            };
        let repo_log_directories = if !minimized && active_tab == BottomPanelTab::RepoLog {
            self.active_tab_log_directories(cx)
        } else {
            Vec::new()
        };
        let cached_list_body = if !minimized && active_tab != BottomPanelTab::Terminal {
            self.bottom_panel.log_body_view.clone().map(|view| {
                let key = self.log_panel_list_cache_key(active_tab, &repo_log_directories, cx);
                view.update(cx, |view, cx| view.sync(key, cx));
                view.cached(gpui_kit::StyleRefinement::default().size_full())
                    .into_any_element()
            })
        } else {
            None
        };
        let terminal_tabs_scroll = self.bottom_panel.terminal_tabs_scroll.clone();
        let terminal_tab_drag_indicator = self.bottom_panel.terminal_tab_drag_indicator;
        let repo_log_scroll = self.bottom_panel.log_panel_scroll.clone();
        let reflog_scroll = self.bottom_panel.reflog_scroll.clone();
        let app_log_scroll = self.bottom_panel.app_log_scroll.clone();
        let callbacks = Self::build_log_panel_callbacks(cx.weak_entity());
        ui::render_log_panel(
            ui::LogPanelProps {
                active_tab,
                minimized,
                repo_tab,
                terminal,
                terminal_tabs,
                active_terminal_index,
                terminal_tabs_scroll,
                terminal_tab_drag_indicator,
                repo_log_directories,
                repo_log_errors_only: self.bottom_panel.log_panel_errors_only,
                repo_log_expanded_entry: self.bottom_panel.log_panel_expanded_entry,
                repo_log_scroll,
                repo_log_last_revision: &mut self.bottom_panel.log_panel_last_revision,
                repo_log_cache: &mut self.bottom_panel.log_panel_cache,
                reflog_entries: &self.bottom_panel.reflog_entries,
                reflog_loading: self.bottom_panel.reflog_loading,
                reflog_error: self.bottom_panel.reflog_error.as_deref(),
                reflog_scroll,
                app_log_filter: self.bottom_panel.app_log_filter,
                app_log_scroll,
                app_log_last_revision: &mut self.bottom_panel.app_log_last_revision,
                app_log_cache: &mut self.bottom_panel.app_log_cache,
                cached_list_body,
            },
            callbacks,
            cx,
        )
        .into_any_element()
    }
}

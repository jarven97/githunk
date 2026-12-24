use super::*;

impl AppShell {
    pub fn reset_blame_view(&mut self) {
        self.file_tree_diff.diff_blame_enabled = false;
        self.file_tree_diff.blame_expanded_line = None;
        self.file_tree_diff.blame_rev_override = None;
        self.file_tree_diff.blame_rev_stack.clear();
        self.file_tree_diff.last_blame_scroll_key = None;
        self.file_tree_diff
            .blame_scroll
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        ui::clear_blame_render_cache();
    }

    pub fn toggle_diff_blame(&mut self, cx: &mut Context<Self>) {
        self.emit_plugin_event(crate::plugin::WorkbenchEvent::DiffViewCleared, cx);
        if self.file_tree_diff.diff_blame_enabled {
            self.reset_blame_view();
        } else {
            self.file_tree_diff.diff_blame_enabled = true;
            self.ensure_active_blame_loaded(cx);
        }
        cx.notify();
    }

    pub fn toggle_blame_line(
        &mut self,
        pos: DiffLinePosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.file_tree_diff.diff_blame_enabled {
            return;
        }
        self.set_code_cursor(pos.clone(), cx);
        self.file_tree_diff.blame_focus_handle.focus(window, cx);
        if self.file_tree_diff.blame_expanded_line.as_ref() == Some(&pos) {
            self.file_tree_diff.blame_expanded_line = None;
        } else {
            self.file_tree_diff.blame_expanded_line = Some(pos);
        }
        cx.notify();
    }

    pub fn click_blame_code_line(
        &mut self,
        pos: DiffLinePosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.file_tree_diff.diff_blame_enabled {
            return;
        }
        self.set_code_cursor(pos.clone(), cx);
        self.file_tree_diff.blame_focus_handle.focus(window, cx);
        self.file_tree_diff.blame_expanded_line = Some(pos);
        cx.notify();
    }

    pub fn close_blame_line(&mut self, cx: &mut Context<Self>) {
        if self.file_tree_diff.blame_expanded_line.take().is_some() {
            cx.notify();
        }
    }

    pub fn annotate_previous_blame(
        &mut self,
        prev_path: PathBuf,
        prev_rev: String,
        cx: &mut Context<Self>,
    ) {
        let current_entry = if let Some((path, rev)) = self.file_tree_diff.blame_rev_override.take()
        {
            Some((path, Some(rev)))
        } else if let Some(key) = self.active_blame_key(cx) {
            Some((key.2, key.3))
        } else {
            None
        };
        if let Some(entry) = current_entry {
            self.file_tree_diff.blame_rev_stack.push(entry);
        }
        self.file_tree_diff.diff_blame_enabled = true;
        self.file_tree_diff.blame_expanded_line = None;
        self.file_tree_diff.blame_rev_override = Some((prev_path, prev_rev));
        self.file_tree_diff.last_blame_scroll_key = None;
        self.file_tree_diff
            .blame_scroll
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        self.ensure_active_blame_loaded(cx);
        cx.notify();
    }

    pub fn blame_go_back(&mut self, cx: &mut Context<Self>) {
        let Some((path, rev)) = self.file_tree_diff.blame_rev_stack.pop() else {
            self.blame_reset_revision(cx);
            return;
        };
        self.file_tree_diff.blame_expanded_line = None;
        self.file_tree_diff.blame_rev_override = rev.map(|r| (path, r));
        self.file_tree_diff.last_blame_scroll_key = None;
        self.file_tree_diff
            .blame_scroll
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        self.ensure_active_blame_loaded(cx);
        cx.notify();
    }

    pub fn blame_reset_revision(&mut self, cx: &mut Context<Self>) {
        self.file_tree_diff.blame_expanded_line = None;
        self.file_tree_diff.blame_rev_override = None;
        self.file_tree_diff.blame_rev_stack.clear();
        self.file_tree_diff.last_blame_scroll_key = None;
        self.file_tree_diff
            .blame_scroll
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        self.ensure_active_blame_loaded(cx);
        cx.notify();
    }

    pub fn active_blame_key(&self, cx: &App) -> Option<BlameCacheKey> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let tab_id = tab_ref.id;
        let worktree = tab_ref.active_worktree.clone();
        if let Some((override_path, override_rev)) = self.file_tree_diff.blame_rev_override.as_ref()
        {
            return Some((
                tab_id,
                worktree,
                override_path.clone(),
                Some(override_rev.clone()),
            ));
        }
        match tab_ref.center_view() {
            CenterView::FilePreview => {
                let path = tab_ref.file_preview_path()?.to_path_buf();
                Some((tab_id, worktree, path, None))
            }
            CenterView::Diff => match tab_ref.active_diff_target()? {
                ActiveDiff::WorkingTree { path } => Some((tab_id, worktree, path, None)),
                ActiveDiff::Commit { oid, path } => {
                    Some((tab_id, worktree, path, Some(githunk_core::oid_hex(&oid))))
                }
                ActiveDiff::Comparison { comparison, path } => match comparison {
                    Comparison::Commits(pair) => Some((
                        tab_id,
                        worktree,
                        path,
                        Some(githunk_core::oid_hex(&pair.target)),
                    )),
                    Comparison::WorkingTree { .. } => Some((tab_id, worktree, path, None)),
                },
            },
            CenterView::Graph | CenterView::PluginView => None,
        }
    }

    pub fn ensure_active_blame_loaded(&mut self, cx: &mut Context<Self>) {
        if !self.file_tree_diff.diff_blame_enabled {
            return;
        }
        let Some(key) = self.active_blame_key(cx) else {
            return;
        };
        self.ensure_blame_loaded_for_key(key, cx);
    }

    pub(crate) fn ensure_blame_loaded_for_key(
        &mut self,
        key: BlameCacheKey,
        cx: &mut Context<Self>,
    ) {
        if self.file_tree_diff.blame_cache.contains(&key) {
            return;
        }
        let Some((tab_id, origin, worktree, generation, context)) =
            self.active_tab().and_then(|tab| {
                let tab = tab.read(cx);
                let context = tab.snapshot.as_ref()?.context.clone();
                Some((
                    tab.id,
                    tab.origin.clone(),
                    tab.active_worktree.clone(),
                    tab.generation,
                    context,
                ))
            })
        else {
            return;
        };
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            return;
        };
        let cancel_token = self.tab_cancel_token(tab_id);
        self.file_tree_diff
            .blame_cache
            .put(key.clone(), BlameCacheEntry::Loading);
        let path = key.2.clone();
        let rev = key.3.clone();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            if cancel_token.is_cancelled() {
                let _ = app.update(cx, |app, cx| {
                    if matches!(
                        app.file_tree_diff.blame_cache.peek(&key),
                        Some(BlameCacheEntry::Loading)
                    ) {
                        app.file_tree_diff.blame_cache.pop(&key);
                        cx.notify();
                    }
                });
                return;
            }
            let result = bundle.advanced.load_file_blame(context, rev, path).await;
            if cancel_token.is_cancelled()
                || matches!(result, Err(githunk_backend::BackendError::Cancelled))
            {
                let _ = app.update(cx, |app, cx| {
                    if matches!(
                        app.file_tree_diff.blame_cache.peek(&key),
                        Some(BlameCacheEntry::Loading)
                    ) {
                        app.file_tree_diff.blame_cache.pop(&key);
                        cx.notify();
                    }
                });
                return;
            }
            let _ = app.update(cx, |app, cx| {
                let still_current = app.repository_tab(tab_id, cx).is_some_and(|tab| {
                    let tab = tab.read(cx);
                    tab.active_worktree == worktree && tab.generation == generation
                });
                if !still_current {
                    if matches!(
                        app.file_tree_diff.blame_cache.peek(&key),
                        Some(BlameCacheEntry::Loading)
                    ) {
                        app.file_tree_diff.blame_cache.pop(&key);
                    }
                    return;
                }
                let entry = match result {
                    Ok(blame) => BlameCacheEntry::Loaded(Arc::new(blame)),
                    Err(err) => BlameCacheEntry::Failed(err.to_string()),
                };
                app.file_tree_diff.blame_cache.put(key, entry);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_blame_commit(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        let Some(tab_id) = self.active_tab().map(|tab| tab.read(cx).id) else {
            return;
        };
        self.show_graph(cx);
        self.reveal_sidebar_commit(tab_id, oid, cx);
    }

    pub fn blame_view_layer(&mut self, cx: &mut Context<Self>) -> ui::BlameViewLayer {
        let enabled = self.file_tree_diff.diff_blame_enabled;
        if enabled {
            self.ensure_active_blame_loaded(cx);
        }
        let mut loading = false;
        let mut error = None;
        let mut file_blame = None;
        if enabled && let Some(key) = self.active_blame_key(cx) {
            if self.file_tree_diff.last_blame_scroll_key.as_ref() != Some(&key) {
                self.file_tree_diff.last_blame_scroll_key = Some(key.clone());
                self.file_tree_diff
                    .blame_scroll
                    .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
            }
            match self.file_tree_diff.blame_cache.peek(&key) {
                Some(BlameCacheEntry::Loading) => loading = true,
                Some(BlameCacheEntry::Loaded(blame)) => file_blame = Some(Arc::clone(blame)),
                Some(BlameCacheEntry::Failed(err)) => error = Some(err.clone()),
                None => {}
            }
        }
        let current_path = self.active_code_file_path(cx);
        let cursor_line = self
            .active_code_cursor(cx)
            .filter(|pos| {
                current_path
                    .as_deref()
                    .is_some_and(|path| pos.path() == path)
            })
            .map(|pos| pos.line());
        let focus_handle = self.file_tree_diff.blame_focus_handle.clone();
        let app_weak = cx.weak_entity();
        ui::BlameViewLayer {
            enabled,
            loading,
            error,
            file_blame,
            expanded_line: self.file_tree_diff.blame_expanded_line.clone(),
            cursor_line,
            focus_handle: Some(focus_handle),
            rev_override: self.file_tree_diff.blame_rev_override.clone(),
            can_go_back: !self.file_tree_diff.blame_rev_stack.is_empty(),
            scroll_handle: self.file_tree_diff.blame_scroll.clone(),
            on_toggle: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, _, cx| {
                    app.update(cx, |app, cx| app.toggle_diff_blame(cx)).ok();
                }
            }),
            on_toggle_line: std::rc::Rc::new({
                let app = app_weak.clone();
                move |pos, window, cx| {
                    app.update(cx, |app, cx| app.toggle_blame_line(pos, window, cx))
                        .ok();
                }
            }),
            on_click_code_line: Some(std::rc::Rc::new({
                let app = app_weak.clone();
                move |pos, window, cx| {
                    app.update(cx, |app, cx| app.click_blame_code_line(pos, window, cx))
                        .ok();
                }
            })),
            on_close_detail: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| app.close_blame_line(cx)).ok();
                }
            }),
            on_open_commit: std::rc::Rc::new({
                let app = app_weak.clone();
                move |oid, _, cx| {
                    app.update(cx, |app, cx| app.open_blame_commit(oid, cx))
                        .ok();
                }
            }),
            on_annotate_previous: std::rc::Rc::new({
                let app = app_weak.clone();
                move |prev_path, prev_rev, _, cx| {
                    app.update(cx, |app, cx| {
                        app.annotate_previous_blame(prev_path, prev_rev, cx)
                    })
                    .ok();
                }
            }),
            on_blame_back: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| app.blame_go_back(cx)).ok();
                }
            }),
            on_blame_reset: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| app.blame_reset_revision(cx)).ok();
                }
            }),
            on_row_context_menu: Some(std::rc::Rc::new(move |line_no, menu, window, cx| {
                let Some(app) = app_weak.upgrade() else {
                    return menu;
                };
                app.update(cx, |app, cx| {
                    app.build_blame_context_menu(line_no, menu, window, cx)
                })
            })),
        }
    }

    pub fn toggle_file_history(&mut self, cx: &mut Context<Self>) {
        self.file_tree_diff.file_history_open = !self.file_tree_diff.file_history_open;
        if self.file_tree_diff.file_history_open {
            self.file_tree_diff.file_history_range = None;
            self.file_tree_diff.file_history_expanded_oid = None;
            self.ensure_active_file_history_loaded(cx);
        }
        cx.notify();
    }

    pub fn open_selection_history(
        &mut self,
        start_line: usize,
        end_line: usize,
        cx: &mut Context<Self>,
    ) {
        let lo = start_line.min(end_line).max(1);
        let hi = start_line.max(end_line).max(1);
        self.file_tree_diff.file_history_open = true;
        self.file_tree_diff.file_history_range = Some((lo, hi));
        self.file_tree_diff.file_history_expanded_oid = None;
        self.ensure_active_file_history_loaded(cx);
        cx.notify();
    }

    pub fn clear_file_history_range(&mut self, cx: &mut Context<Self>) {
        if self.file_tree_diff.file_history_range.take().is_some() {
            self.file_tree_diff.file_history_expanded_oid = None;
            self.ensure_active_file_history_loaded(cx);
            cx.notify();
        }
    }

    pub fn close_file_history(&mut self, cx: &mut Context<Self>) {
        if self.file_tree_diff.file_history_open {
            self.file_tree_diff.file_history_open = false;
            self.file_tree_diff.file_history_range = None;
            self.file_tree_diff.file_history_expanded_oid = None;
            cx.notify();
        }
    }

    pub fn toggle_file_history_patch(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        if self.file_tree_diff.file_history_expanded_oid == Some(oid) {
            self.file_tree_diff.file_history_expanded_oid = None;
        } else {
            self.file_tree_diff.file_history_expanded_oid = Some(oid);
        }
        cx.notify();
    }

    pub fn active_file_history_key(&self, cx: &App) -> Option<FileHistoryCacheKey> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let tab_id = tab_ref.id;
        let worktree = tab_ref.active_worktree.clone();
        let path = match tab_ref.center_view() {
            CenterView::FilePreview => tab_ref.file_preview_path()?.to_path_buf(),
            CenterView::Diff => tab_ref.active_diff_target()?.path().to_path_buf(),
            CenterView::Graph | CenterView::PluginView => return None,
        };
        Some((
            tab_id,
            worktree,
            path,
            self.file_tree_diff.file_history_range,
        ))
    }

    pub fn ensure_active_file_history_loaded(&mut self, cx: &mut Context<Self>) {
        if !self.file_tree_diff.file_history_open {
            return;
        }
        let Some(key) = self.active_file_history_key(cx) else {
            return;
        };
        if self.file_tree_diff.file_history_cache.contains(&key) {
            return;
        }
        let Some((tab_id, origin, worktree, generation, context)) =
            self.active_tab().and_then(|tab| {
                let tab = tab.read(cx);
                let context = tab.snapshot.as_ref()?.context.clone();
                Some((
                    tab.id,
                    tab.origin.clone(),
                    tab.active_worktree.clone(),
                    tab.generation,
                    context,
                ))
            })
        else {
            return;
        };
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            return;
        };
        let cancel_token = self.tab_cancel_token(tab_id);
        self.file_tree_diff
            .file_history_cache
            .put(key.clone(), FileHistoryCacheEntry::Loading);
        let path = key.2.clone();
        let range = key.3;
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            if cancel_token.is_cancelled() {
                let _ = app.update(cx, |app, cx| {
                    if matches!(
                        app.file_tree_diff.file_history_cache.peek(&key),
                        Some(FileHistoryCacheEntry::Loading)
                    ) {
                        app.file_tree_diff.file_history_cache.pop(&key);
                        cx.notify();
                    }
                });
                return;
            }
            let result = match range {
                Some((lo, hi)) => {
                    bundle
                        .advanced
                        .load_line_history(context, path, lo, hi, 100)
                        .await
                }
                None => bundle.advanced.load_file_history(context, path, 200).await,
            };
            if cancel_token.is_cancelled()
                || matches!(result, Err(githunk_backend::BackendError::Cancelled))
            {
                let _ = app.update(cx, |app, cx| {
                    if matches!(
                        app.file_tree_diff.file_history_cache.peek(&key),
                        Some(FileHistoryCacheEntry::Loading)
                    ) {
                        app.file_tree_diff.file_history_cache.pop(&key);
                        cx.notify();
                    }
                });
                return;
            }
            let _ = app.update(cx, |app, cx| {
                let still_current = app.repository_tab(tab_id, cx).is_some_and(|tab| {
                    let tab = tab.read(cx);
                    tab.active_worktree == worktree && tab.generation == generation
                });
                if !still_current {
                    if matches!(
                        app.file_tree_diff.file_history_cache.peek(&key),
                        Some(FileHistoryCacheEntry::Loading)
                    ) {
                        app.file_tree_diff.file_history_cache.pop(&key);
                    }
                    return;
                }
                let entry = match result {
                    Ok(entries) => FileHistoryCacheEntry::Loaded(Arc::new(entries)),
                    Err(err) => FileHistoryCacheEntry::Failed(err.to_string()),
                };
                app.file_tree_diff.file_history_cache.put(key, entry);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn file_history_view_layer(&mut self, cx: &mut Context<Self>) -> ui::FileHistoryViewLayer {
        let open = self.file_tree_diff.file_history_open;
        if open {
            self.ensure_active_file_history_loaded(cx);
        }
        let mut loading = false;
        let mut error = None;
        let mut entries = None;
        let mut current_path = None;
        if let Some(key) = self.active_file_history_key(cx) {
            current_path = Some(key.2.clone());
            if open {
                match self.file_tree_diff.file_history_cache.peek(&key) {
                    Some(FileHistoryCacheEntry::Loading) => loading = true,
                    Some(FileHistoryCacheEntry::Loaded(list)) => entries = Some(Arc::clone(list)),
                    Some(FileHistoryCacheEntry::Failed(err)) => error = Some(err.clone()),
                    None => {}
                }
            }
        }
        let selected_oid = self.active_tab().and_then(|tab| {
            let tab_ref = tab.read(cx);
            match tab_ref.active_diff_target() {
                Some(ActiveDiff::Commit { oid, .. }) => Some(oid),
                Some(ActiveDiff::Comparison {
                    comparison: Comparison::WorkingTree { oid },
                    ..
                }) => Some(oid),
                _ => None,
            }
        });
        let app_weak = cx.weak_entity();
        ui::FileHistoryViewLayer {
            open,
            loading,
            error,
            current_path,
            line_range: self.file_tree_diff.file_history_range,
            entries,
            selected_oid,
            expanded_oid: self.file_tree_diff.file_history_expanded_oid,
            on_toggle: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, _, cx| {
                    app.update(cx, |app, cx| app.toggle_file_history(cx)).ok();
                }
            }),
            on_open_selection: std::rc::Rc::new({
                let app = app_weak.clone();
                move |lo, hi, _, cx| {
                    app.update(cx, |app, cx| app.open_selection_history(lo, hi, cx))
                        .ok();
                }
            }),
            on_clear_range: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| app.clear_file_history_range(cx))
                        .ok();
                }
            }),
            on_close: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| app.close_file_history(cx)).ok();
                }
            }),
            on_open_commit: std::rc::Rc::new({
                let app = app_weak.clone();
                move |oid, _, cx| {
                    app.update(cx, |app, cx| app.open_blame_commit(oid, cx))
                        .ok();
                }
            }),
            on_toggle_patch: std::rc::Rc::new({
                let app = app_weak.clone();
                move |oid, _, cx| {
                    app.update(cx, |app, cx| app.toggle_file_history_patch(oid, cx))
                        .ok();
                }
            }),
            on_select_revision: std::rc::Rc::new({
                let app = app_weak.clone();
                move |oid, path, _, cx| {
                    app.update(cx, |app, cx| app.open_file_history_revision(oid, path, cx))
                        .ok();
                }
            }),
            on_compare_with_worktree: std::rc::Rc::new({
                let app = app_weak.clone();
                move |oid, path, _, cx| {
                    app.update(cx, |app, cx| {
                        app.compare_file_history_with_worktree(oid, path, cx)
                    })
                    .ok();
                }
            }),
            on_restore_version: std::rc::Rc::new(move |oid, path, _, cx| {
                app_weak
                    .update(cx, |app, cx| {
                        app.restore_file_history_version(oid, path, cx)
                    })
                    .ok();
            }),
        }
    }

    /// IDEA/Fork-style File History click: selects `oid` + `path` in the left
    /// Diff pane while keeping the File History drawer open.
    pub fn open_file_history_revision(
        &mut self,
        oid: [u8; 20],
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.reset_blame_view();
        tab.update(cx, |tab, cx| {
            tab.select_commit_single(oid);
            tab.select_commit_path_unchecked(oid, path.clone());
            tab.error = None;
            cx.notify();
        });
        let has_files = tab.read(cx).commit_files(oid).is_some();
        self.load_commit_diff(tab.clone(), cx);
        if !has_files {
            self.load_commit_files(tab, oid, cx);
        }
        self.sync_commit_file_tree(cx);
        cx.notify();
    }

    /// Compares a historical revision of `path` directly against the current
    /// working tree in the left Diff pane.
    pub fn compare_file_history_with_worktree(
        &mut self,
        oid: [u8; 20],
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.reset_blame_view();
        tab.update(cx, |tab, cx| {
            tab.select_commit_single(oid);
            tab.compare_commit_with_working_tree(oid);
            tab.select_comparison_path(path.clone());
            tab.error = None;
            cx.notify();
        });
        let target = Comparison::WorkingTree { oid };
        self.sync_commit_file_tree(cx);
        self.load_comparison_files(tab.clone(), target, cx);
        self.load_comparison_diff(tab, cx);
        cx.notify();
    }

    /// Restores `path` in the working tree to its contents at `oid` via
    /// `git checkout <oid> -- <path>`.
    pub fn restore_file_history_version(
        &mut self,
        oid: [u8; 20],
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, origin, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            let context = tab.snapshot.as_ref()?.context.clone();
            Some((
                tab.id,
                tab.origin.clone(),
                context,
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("history.restoring").to_string());
            tab.error = None;
            tab.notice = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let oid_hex = githunk_core::oid_hex(&oid);
        let short_oid: String = oid_hex.chars().take(7).collect();
        let path_str = path.to_string_lossy().into_owned();
        let notice = t!(
            "history.restored_notice",
            path = &path_str,
            rev = &short_oid
        )
        .to_string();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .write
                .restore_file_from_revision(context, oid_hex, path)
                .await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                let _ = app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut succeeded = false;
                let accepted = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                        || !tab.finish_operation(operation_generation)
                    {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            tab.notice = Some(notice);
                            succeeded = true;
                        }
                        Err(err) => {
                            tab.error = Some(err.to_string());
                        }
                    }
                    cx.notify();
                    true
                });
                if accepted {
                    app.suppress_watcher_after_internal_op();
                    if succeeded {
                        app.refresh_tab(current, cx);
                    } else {
                        app.refresh_tab_after_failure(current, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

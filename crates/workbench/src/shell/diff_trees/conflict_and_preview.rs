use super::*;

impl AppShell {
    pub fn clear_conflict_editor_state(&mut self) {
        if self.search_inputs.editor_search_target == EditorSearchTarget::ConflictResult {
            self.search_inputs.editor_search_open = false;
            self.search_inputs.editor_search_target = EditorSearchTarget::None;
        }
        self.file_tree_diff.conflict_model_key = None;
        self.file_tree_diff.conflict_model = None;
        self.file_tree_diff.conflict_result_textarea = None;
        self.file_tree_diff._conflict_result_subscription = None;
        self.file_tree_diff.conflict_result_last_synced.clear();
        self.file_tree_diff
            .conflict_result_last_synced
            .shrink_to_fit();
        self.file_tree_diff.conflict_inline_editing = false;
    }

    pub fn toggle_conflict_show_base(&mut self, cx: &mut Context<Self>) {
        let next = !self.file_tree_diff.conflict_show_base;
        self.file_tree_diff.conflict_show_base = next;
        self.settings_form.settings.conflict_show_base = next;
        self.save_settings();
        cx.notify();
    }

    pub fn ensure_conflict_result_textarea(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        if let Some(editor) = self.file_tree_diff.conflict_result_textarea.clone() {
            return editor;
        }
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false)
                .searchable(false)
                .context_menu(false);
            ui::configure_conflict_result_scrollbar(&mut state);
            state
        });
        let subscription = cx.subscribe(&editor, |app, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let value = input.read(cx).value().to_string();
                if value != app.file_tree_diff.conflict_result_last_synced {
                    app.file_tree_diff.conflict_result_last_synced = value.clone();
                    if let Some(model) = app.file_tree_diff.conflict_model.as_mut() {
                        model.manual_override = Some(value);
                    }
                    cx.notify();
                }
            }
        });
        self.file_tree_diff.conflict_result_textarea = Some(editor.clone());
        self.file_tree_diff._conflict_result_subscription = Some(subscription);
        editor
    }

    pub fn sync_conflict_editor_state(
        &mut self,
        tab_id: u64,
        worktree: &Path,
        diff: &FileDiff,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        const ASYNC_CONFLICT_PARSE_BYTES: usize = 128 * 1024;
        let key = (
            tab_id,
            worktree.to_path_buf(),
            diff.path.clone(),
            diff.fingerprint,
        );
        if self.file_tree_diff.conflict_model_key.as_ref() == Some(&key) {
            return;
        }
        let working = diff
            .conflict_stages
            .as_ref()
            .map(|s| s.working.as_str())
            .unwrap_or("");
        let base = diff
            .conflict_stages
            .as_ref()
            .and_then(|stages| stages.base.as_deref().map(String::as_str));
        if !cfg!(any(test, feature = "test-support")) && working.len() > ASYNC_CONFLICT_PARSE_BYTES
        {
            self.file_tree_diff.conflict_model_key = Some(key.clone());
            self.file_tree_diff.conflict_model = None;
            let working_owned = working.to_owned();
            let base_owned = base.map(str::to_owned);
            let diff_path = diff.path.clone();
            let app = cx.weak_entity();
            let window_handle = window.window_handle();
            cx.spawn(async move |_, cx| {
                let (model, has_conflicts, initial_result, first_conflict_offset) =
                    run_on_compute_pool(cx.background_executor(), move || {
                        let model = ui::ThreeWayConflictModel::parse_with_base(
                            &working_owned,
                            base_owned.as_deref(),
                        );
                        let has_conflicts = model.total_conflicts() > 0;
                        let initial_result = model.live_result();
                        let first_conflict_offset = first_conflict_marker_offset(&initial_result);
                        (model, has_conflicts, initial_result, first_conflict_offset)
                    })
                    .await;
                let _ = window_handle.update(cx, |_, win, cx| {
                    let _ = app.update(cx, |app, cx| {
                        if app.file_tree_diff.conflict_model_key.as_ref() != Some(&key) {
                            return;
                        }
                        app.apply_parsed_conflict_model(
                            model,
                            has_conflicts,
                            initial_result,
                            first_conflict_offset,
                            &diff_path,
                            win,
                            cx,
                        );
                        cx.notify();
                    });
                });
            })
            .detach();
            return;
        }
        let model = ui::ThreeWayConflictModel::parse_with_base(working, base);
        let has_conflicts = model.total_conflicts() > 0;
        let initial_result = model.live_result();
        let first_conflict_offset = first_conflict_marker_offset(&initial_result);
        self.file_tree_diff.conflict_model_key = Some(key);
        self.apply_parsed_conflict_model(
            model,
            has_conflicts,
            initial_result,
            first_conflict_offset,
            &diff.path,
            window,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_parsed_conflict_model(
        &mut self,
        model: ui::ThreeWayConflictModel,
        has_conflicts: bool,
        initial_result: String,
        first_conflict_offset: Option<usize>,
        diff_path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.file_tree_diff.conflict_model = Some(model);
        self.file_tree_diff.conflict_inline_editing = false;
        self.file_tree_diff.conflict_result_last_synced = initial_result.clone();
        self.file_tree_diff.conflict_current_scroll = ui::ConflictPaneScroll::new();
        self.file_tree_diff.conflict_incoming_scroll = ui::ConflictPaneScroll::new();
        if has_conflicts {
            self.scroll_conflict_to_hunk(0);
        }
        let lang = ui::detect_language(diff_path).unwrap_or_else(|| "plain".to_owned());
        let editor = self.ensure_conflict_result_textarea(window, cx);
        editor.update(cx, |input, cx| {
            input.set_highlighter(lang, cx);
            input.set_value(initial_result, window, cx);
            if let Some(offset) = first_conflict_offset {
                input.set_selected_range(offset..offset, cx);
            }
        });
    }

    pub(crate) fn sync_conflict_textarea_from_model(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = self
            .file_tree_diff
            .conflict_model
            .as_ref()
            .map(ui::ThreeWayConflictModel::live_result)
        else {
            return;
        };
        if self.file_tree_diff.conflict_result_last_synced != text {
            self.file_tree_diff.conflict_result_last_synced = text.clone();
            let textarea = self.ensure_conflict_result_textarea(window, cx);
            textarea.update(cx, |input, cx| {
                input.replace_all(text, window, cx);
            });
        }
    }

    pub fn conflict_toggle_hunk_side(
        &mut self,
        hunk_index: usize,
        side: ui::ConflictSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(model) = self.file_tree_diff.conflict_model.as_mut() {
            model.toggle_side(hunk_index, side);
            self.sync_conflict_textarea_from_model(window, cx);
            cx.notify();
        }
    }

    pub fn conflict_set_hunk_choice(
        &mut self,
        hunk_index: usize,
        choice: ui::ConflictHunkChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(model) = self.file_tree_diff.conflict_model.as_mut() {
            model.set_choice(hunk_index, choice);
            self.sync_conflict_textarea_from_model(window, cx);
            cx.notify();
        }
    }

    pub fn conflict_apply_all_choice(
        &mut self,
        choice: ui::ConflictHunkChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(model) = self.file_tree_diff.conflict_model.as_mut() {
            model.apply_all(choice);
            self.sync_conflict_textarea_from_model(window, cx);
            cx.notify();
        }
    }

    pub fn conflict_sync_result_from_choices(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(model) = self.file_tree_diff.conflict_model.as_mut() {
            model.clear_manual_override();
            self.sync_conflict_textarea_from_model(window, cx);
            cx.notify();
        }
    }

    pub fn conflict_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self
            .file_tree_diff
            .conflict_model
            .as_mut()
            .is_some_and(ui::ThreeWayConflictModel::undo);
        if changed {
            self.sync_conflict_textarea_from_model(window, cx);
            cx.notify();
        }
        changed
    }

    pub fn conflict_redo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self
            .file_tree_diff
            .conflict_model
            .as_mut()
            .is_some_and(ui::ThreeWayConflictModel::redo);
        if changed {
            self.sync_conflict_textarea_from_model(window, cx);
            cx.notify();
        }
        changed
    }

    pub fn save_active_resolved_conflict(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let (target, change_is_conflict, is_submodule_diff, busy) = {
            let tab_ref = tab.read(cx);
            let target = tab_ref.active_diff_target();
            let change_is_conflict = matches!(target, Some(ActiveDiff::WorkingTree { .. }))
                && tab_ref.selected_change().is_some_and(|c| c.is_conflict());
            let is_submodule_diff = tab_ref.diff().is_some_and(|d| d.submodule.is_some());
            (
                target,
                change_is_conflict,
                is_submodule_diff,
                tab_ref.busy.is_some(),
            )
        };
        let Some(ActiveDiff::WorkingTree { path }) = target else {
            return false;
        };
        if !change_is_conflict || is_submodule_diff {
            return false;
        }
        if busy {
            return true;
        }
        if let Some(model) = self.file_tree_diff.conflict_model.as_ref() {
            if model.is_ready_to_save() {
                let content = model.live_result();
                self.save_and_stage_resolved_conflict(path, content, cx);
            } else {
                let diff_state = self.diff_state(&tab, cx);
                self.conflict_step_unresolved(&diff_state, true, cx);
            }
            return true;
        }
        false
    }

    pub fn toggle_conflict_inline_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.file_tree_diff.conflict_inline_editing = !self.file_tree_diff.conflict_inline_editing;
        if self.file_tree_diff.conflict_inline_editing {
            let editor = self.ensure_conflict_result_textarea(window, cx);
            let focus = editor.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        } else {
            let focus = self.file_tree_diff.conflict_focus_handle.clone();
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    pub(crate) fn scroll_conflict_to_hunk(&self, hunk_ix: usize) {
        let Some(model) = self.file_tree_diff.conflict_model.as_ref() else {
            return;
        };
        let show_base = self.file_tree_diff.conflict_show_base;
        if self.file_tree_diff.conflict_view_mode == settings::ConflictViewMode::Inline {
            if let Some(row) = ui::conflict_inline_row_index_for_hunk(model, show_base, hunk_ix) {
                self.file_tree_diff
                    .conflict_current_scroll
                    .vertical
                    .scroll_to_item(row, ScrollStrategy::Center);
            }
        } else {
            if let Some(row) = ui::conflict_row_index_for_hunk(
                model,
                ui::ConflictSide::Current,
                show_base,
                hunk_ix,
            ) {
                self.file_tree_diff
                    .conflict_current_scroll
                    .vertical
                    .scroll_to_item(row, ScrollStrategy::Center);
            }
            if let Some(row) = ui::conflict_row_index_for_hunk(
                model,
                ui::ConflictSide::Incoming,
                show_base,
                hunk_ix,
            ) {
                self.file_tree_diff
                    .conflict_incoming_scroll
                    .vertical
                    .scroll_to_item(row, ScrollStrategy::Center);
            }
        }
    }

    pub fn conflict_step_unresolved(
        &mut self,
        _diff_state: &Entity<DiffState>,
        forward: bool,
        cx: &mut Context<Self>,
    ) {
        let mode = self.file_tree_diff.conflict_view_mode;
        if let Some(hunk_ix) = self
            .file_tree_diff
            .conflict_model
            .as_mut()
            .and_then(|model| model.next_unresolved(forward))
        {
            if mode == settings::ConflictViewMode::Inline {
                self.file_tree_diff.conflict_inline_editing = false;
            }
            self.scroll_conflict_to_hunk(hunk_ix);
            cx.notify();
        }
    }

    pub fn is_showing_structured_conflict(&self, cx: &App) -> bool {
        if self.file_tree_diff.conflict_model.is_none()
            || (self.file_tree_diff.conflict_view_mode == settings::ConflictViewMode::Inline
                && self.file_tree_diff.conflict_inline_editing)
        {
            return false;
        }
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let tab_ref = tab.read(cx);
        if tab_ref.center_view() != CenterView::Diff {
            return false;
        }
        let is_working_tree = tab_ref.selected_commit().is_none()
            && tab_ref.comparison_target().is_none()
            && tab_ref.selected_commits().is_empty();
        is_working_tree
            && tab_ref.selected_change().is_some_and(|c| c.is_conflict())
            && tab_ref.diff().is_none_or(|d| d.submodule.is_none())
    }

    pub fn active_conflict_path(&self, cx: &App) -> Option<String> {
        self.active_tab().and_then(|tab| {
            tab.read(cx)
                .selected_change()
                .map(|c| c.path.display().to_string())
        })
    }

    pub fn scroll_conflict_side_to_line(&self, side: DiffSide, line: usize) {
        let Some(model) = self.file_tree_diff.conflict_model.as_ref() else {
            return;
        };
        let (conflict_side, scroll) = match side {
            DiffSide::Original => (
                ui::ConflictSide::Current,
                &self.file_tree_diff.conflict_current_scroll.vertical,
            ),
            DiffSide::Modified => (
                ui::ConflictSide::Incoming,
                &self.file_tree_diff.conflict_incoming_scroll.vertical,
            ),
        };
        if let Some(row) = ui::conflict_row_index_for_line(
            model,
            conflict_side,
            self.file_tree_diff.conflict_show_base,
            line,
        ) {
            scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
    }

    pub fn conflict_click_line(
        &mut self,
        side: ui::ConflictSide,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.active_conflict_path(cx) else {
            return;
        };
        let diff_side = match side {
            ui::ConflictSide::Current => DiffSide::Original,
            ui::ConflictSide::Incoming => DiffSide::Modified,
        };
        let pos = DiffLinePosition::new(path, diff_side, line);
        self.set_code_cursor(pos.clone(), cx);
        self.file_tree_diff.conflict_focus_handle.focus(window, cx);
        self.search_inputs
            .diff_search
            .record_clicked_position(pos, DiffMode::Split);
    }

    pub fn conflict_select_word(
        &mut self,
        side: ui::ConflictSide,
        line: usize,
        byte_offset: usize,
        word: String,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.active_conflict_path(cx) else {
            return;
        };
        if let Some(model) = self.file_tree_diff.conflict_model.as_ref() {
            self.search_inputs
                .diff_search
                .sync_for_conflict_model(&path, model);
        }
        let diff_side = match side {
            ui::ConflictSide::Current => DiffSide::Original,
            ui::ConflictSide::Incoming => DiffSide::Modified,
        };
        if self.search_inputs.diff_search.select_word_in_conflict(
            &path,
            diff_side,
            line,
            byte_offset,
            &word,
        ) {
            cx.notify();
        }
    }

    pub fn set_diff_split_ratio(&mut self, ratio: f32, persist: bool, cx: &mut Context<Self>) {
        if !ratio.is_finite() {
            return;
        }
        let clamped = ratio.clamp(
            settings::DIFF_SPLIT_RATIO_MIN,
            settings::DIFF_SPLIT_RATIO_MAX,
        );
        let changed = (self.file_tree_diff.diff_split_ratio - clamped).abs() > 0.0005;
        if changed {
            self.file_tree_diff.diff_split_ratio = clamped;
        }
        if persist {
            let stored = if (clamped - settings::DEFAULT_DIFF_SPLIT_RATIO).abs() < 0.001 {
                None
            } else {
                Some(clamped)
            };
            if self.settings_form.settings.diff_split_ratio != stored {
                self.settings_form.settings.diff_split_ratio = stored;
                self.schedule_save_settings_debounced(cx);
            }
            if changed {
                cx.notify();
            }
        }
    }

    pub fn toggle_diff_markdown_preview(&mut self, cx: &mut Context<Self>) {
        let next = !self.file_tree_diff.diff_markdown_preview;
        self.file_tree_diff.diff_markdown_preview = next;
        self.settings_form.settings.diff_markdown_preview = next;
        self.save_settings();
        cx.notify();
    }

    pub fn toggle_diff_full_context(&mut self, state: &Entity<DiffState>, cx: &mut Context<Self>) {
        let next = !self.file_tree_diff.diff_full_context;
        self.file_tree_diff.diff_full_context = next;
        // Only re-project the active DiffState now; cached DiffStates lazily
        // sync full_context when next displayed via `apply_diff_state_preferences`.
        state.update(cx, |state, cx| {
            if next || is_unchanged_two_sided_diff(state.files()) {
                state.set_context_lines(None, cx);
                state.expand_unchanged(cx);
            } else {
                state.set_context_lines(Some(3), cx);
                state.collapse_unchanged(cx);
            }
        });
        self.settings_form.settings.diff_full_context = next;
        self.save_settings();
        cx.notify();
    }

    /// Switches the text encoding of the currently active Diff or File Preview
    /// file in-memory and re-renders immediately without re-reading from disk.
    pub fn set_active_file_encoding(
        &mut self,
        encoding: githunk_core::TextEncoding,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (center_view, target, target_path) = {
            let t = tab.read(cx);
            let target = t.active_diff_target();
            let path = match t.center_view() {
                CenterView::FilePreview => t.file_preview_path().map(Path::to_path_buf),
                _ => match target.as_ref() {
                    Some(ActiveDiff::Comparison { .. }) => {
                        t.comparison_diff().map(|d| d.path.clone())
                    }
                    _ => t.diff().map(|d| d.path.clone()),
                },
            };
            (t.center_view(), target, path)
        };
        let Some(path) = target_path else {
            return;
        };
        let updated = tab.update(cx, |t, cx| {
            let changed = t.set_file_encoding(&path, encoding);
            if changed {
                cx.notify();
            }
            changed
        });
        if !updated {
            return;
        }
        if center_view != CenterView::FilePreview {
            let active_diff = {
                let t = tab.read(cx);
                match target.as_ref() {
                    Some(ActiveDiff::Comparison { .. }) => t.comparison_diff().cloned(),
                    _ => t.diff().cloned(),
                }
            };
            if let Some(diff) = active_diff {
                let state = match target.as_ref() {
                    Some(ActiveDiff::Comparison { comparison, path }) => {
                        self.comparison_diff_state(&tab, *comparison, path, cx)
                    }
                    _ => self.diff_state(&tab, cx),
                };
                let parsed_from_full = !diff.full_patch.trim().is_empty();
                let source_arc = if parsed_from_full {
                    Arc::clone(&diff.full_patch)
                } else {
                    Arc::clone(&diff.patch)
                };
                let inline_unit = self.file_tree_diff.diff_inline_mode.to_inline_unit();
                const ASYNC_ENCODING_REPARSE_BYTES: usize = 64 * 1024;
                if !cfg!(any(test, feature = "test-support"))
                    && source_arc.len() > ASYNC_ENCODING_REPARSE_BYTES
                {
                    let app = cx.weak_entity();
                    cx.spawn(async move |_, cx| {
                        let source_for_parse = Arc::clone(&source_arc);
                        let parsed = run_on_compute_pool(cx.background_executor(), move || {
                            let source = source_for_parse.as_str();
                            if source.trim().is_empty() {
                                Vec::new()
                            } else {
                                let display_patch = prepare_display_patch(source);
                                DiffFile::parse(display_patch.as_ref())
                                    .unwrap_or_default()
                                    .into_iter()
                                    .map(|mut file| {
                                        if parsed_from_full {
                                            file.populate_full_lines_from_hunks();
                                        }
                                        file.recompute_inline_highlights(inline_unit);
                                        apply_extra_language_override(file)
                                    })
                                    .collect()
                            }
                        })
                        .await;
                        let _ = app.update(cx, |app, cx| {
                            app.apply_diff_state_preferences_preserving_scroll(
                                &state,
                                Some(parsed),
                                source_arc.as_str(),
                                cx,
                            );
                            cx.notify();
                        });
                    })
                    .detach();
                } else {
                    let source = source_arc.as_str();
                    let parsed: Vec<DiffFile> = if source.trim().is_empty() {
                        Vec::new()
                    } else {
                        let display_patch = prepare_display_patch(source);
                        DiffFile::parse(display_patch.as_ref())
                            .unwrap_or_default()
                            .into_iter()
                            .map(|mut file| {
                                if parsed_from_full {
                                    file.populate_full_lines_from_hunks();
                                }
                                file.recompute_inline_highlights(inline_unit);
                                apply_extra_language_override(file)
                            })
                            .collect()
                    };
                    self.apply_diff_state_preferences_preserving_scroll(
                        &state,
                        Some(parsed),
                        source,
                        cx,
                    );
                }
            }
        }
        cx.notify();
    }

    pub fn set_diff_inline_mode(
        &mut self,
        state: &Entity<DiffState>,
        mode: settings::DiffInlineMode,
        cx: &mut Context<Self>,
    ) {
        if self.file_tree_diff.diff_inline_mode == mode {
            return;
        }
        self.file_tree_diff.diff_inline_mode = mode;
        let unit = mode.to_inline_unit();
        // Update only the active DiffState immediately; inactive cached states
        // lazily sync their inline unit when next displayed via
        // `apply_diff_state_preferences`, avoiding synchronous N-file stalls.
        state.update(cx, |state, cx| state.set_inline_unit(unit, cx));
        self.settings_form.settings.diff_inline_mode = mode;
        self.save_settings();
        self.file_tree_diff
            .diff_center_view
            .update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub fn set_active_hunk_index(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.file_tree_diff.active_hunk_index != index {
            self.file_tree_diff.active_hunk_index = index;
            cx.notify();
        }
    }

    pub(crate) fn parsed_single_file_patch(
        &mut self,
        fingerprint: u64,
        patch: &str,
    ) -> Option<Arc<githunk_core::ParsedPatch>> {
        if let Some((cached_fp, cached)) =
            self.file_tree_diff.parsed_single_file_patch_cache.as_ref()
            && *cached_fp == fingerprint
        {
            return Some(Arc::clone(cached));
        }
        let parsed = Arc::new(githunk_core::parse_single_file_patch(patch)?);
        self.file_tree_diff.parsed_single_file_patch_cache =
            Some((fingerprint, Arc::clone(&parsed)));
        Some(parsed)
    }

    pub fn diff_step_hunk(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let (target, active_diff, is_conflict_editor) = {
            let tab_ref = tab.read(cx);
            if tab_ref.center_view() != CenterView::Diff {
                return false;
            }
            let target = tab_ref.active_diff_target();
            let active_diff = match target.as_ref() {
                Some(ActiveDiff::Comparison { .. }) => tab_ref.comparison_diff().cloned(),
                _ => tab_ref.diff().cloned(),
            };
            let is_working_tree = matches!(target, Some(ActiveDiff::WorkingTree { .. }));
            let is_conflict_editor = is_working_tree
                && tab_ref.selected_change().is_some_and(|c| c.is_conflict())
                && self.file_tree_diff.conflict_model.is_some();
            (target, active_diff, is_conflict_editor)
        };
        if is_conflict_editor {
            return false;
        }
        if let Some((multi_state, _)) = self.peek_active_multi_file_diff(cx) {
            return multi_state.update(cx, |s, cx| s.scroll_to_hunk(delta >= 0, cx));
        }
        let Some(diff) = active_diff.as_ref() else {
            return false;
        };
        let Some(parsed) = self.parsed_single_file_patch(diff.fingerprint, &diff.patch) else {
            return false;
        };
        let Some(next_ix) = step_hunk_index(
            self.file_tree_diff.active_hunk_index,
            parsed.hunks.len(),
            delta,
        ) else {
            return false;
        };
        let diff_state = match target.as_ref() {
            Some(ActiveDiff::Comparison { comparison, path }) => {
                self.comparison_diff_state(&tab, *comparison, path, cx)
            }
            _ => self.diff_state(&tab, cx),
        };
        let path_str = target
            .as_ref()
            .map(|t| t.path().display().to_string())
            .or_else(|| {
                diff_state
                    .read(cx)
                    .files()
                    .first()
                    .map(|f| f.path().to_string())
            })
            .unwrap_or_default();
        let pos = hunk_scroll_position(&path_str, &parsed.hunks[next_ix]);
        self.file_tree_diff.active_hunk_index = next_ix;
        diff_state.update(cx, |state, cx| state.scroll_to_line(pos, cx));
        cx.notify();
        true
    }

    pub fn diff_active_hunk_action(
        &mut self,
        kind: PartialPatchKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let (patch_fp, patch_str, change_is_staged) = {
            let tab_ref = tab.read(cx);
            if tab_ref.center_view() != CenterView::Diff || tab_ref.busy.is_some() {
                return false;
            }
            let Some(ActiveDiff::WorkingTree { .. }) = tab_ref.active_diff_target() else {
                return false;
            };
            let Some(change) = tab_ref.selected_change() else {
                return false;
            };
            if change.is_conflict() {
                return false;
            }
            let Some(diff) = tab_ref.diff() else {
                return false;
            };
            (
                diff.fingerprint,
                Arc::clone(&diff.patch),
                change.is_staged(),
            )
        };
        let valid_for_stage_state = match kind {
            PartialPatchKind::Stage | PartialPatchKind::Discard => !change_is_staged,
            PartialPatchKind::Unstage => change_is_staged,
        };
        if !valid_for_stage_state {
            return false;
        }
        let Some(parsed) = self.parsed_single_file_patch(patch_fp, &patch_str) else {
            return false;
        };
        if parsed.hunks.is_empty() {
            return false;
        }
        let hunk_idx = self
            .file_tree_diff
            .active_hunk_index
            .min(parsed.hunks.len() - 1);
        let Some(hunk_patch) = githunk_core::build_hunk_patch(&parsed, hunk_idx) else {
            return false;
        };
        match kind {
            PartialPatchKind::Stage | PartialPatchKind::Unstage => {
                self.apply_partial_patch(hunk_patch, kind, cx);
            }
            PartialPatchKind::Discard => {
                self.confirm_discard_patch(hunk_patch, window, cx);
            }
        }
        true
    }

    pub fn apply_partial_patch(
        &mut self,
        patch: String,
        kind: PartialPatchKind,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.apply_partial_patch_on_tab(tab, patch, kind, cx);
    }

    pub fn apply_partial_patch_on_tab(
        &mut self,
        tab: Entity<RepoTab>,
        patch: String,
        kind: PartialPatchKind,
        cx: &mut Context<Self>,
    ) {
        let Some((id, origin, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.origin.clone(),
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            return;
        };
        let busy_label = match kind {
            PartialPatchKind::Stage => t!("diff.stage_hunk_busy").to_string(),
            PartialPatchKind::Unstage => t!("diff.unstage_hunk_busy").to_string(),
            PartialPatchKind::Discard => t!("diff.discard_hunk_busy").to_string(),
        };
        let op_name = match kind {
            PartialPatchKind::Stage => "stage-patch",
            PartialPatchKind::Unstage => "unstage-patch",
            PartialPatchKind::Discard => "discard-patch",
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(busy_label);
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let app = cx.weak_entity();
        let patch_bytes = patch.into_bytes();
        cx.spawn(async move |_, cx| {
            let result = match kind {
                PartialPatchKind::Stage => bundle.write.stage_patch(context, patch_bytes).await,
                PartialPatchKind::Unstage => bundle.write.unstage_patch(context, patch_bytes).await,
                PartialPatchKind::Discard => bundle.write.discard_patch(context, patch_bytes).await,
            };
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
                let mut failed = false;
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed("git", op_name, "partial patch".to_string(), started);
                            tab.finish_operation(operation_generation)
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                op_name,
                                error.to_string(),
                                started,
                            );
                            if !tab.finish_operation(operation_generation) {
                                return false;
                            }
                            tab.error = Some(error.to_string());
                            failed = true;
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                } else if failed {
                    app.refresh_tab_after_failure(current, cx);
                }
            });
        })
        .detach();
    }
}

pub fn step_hunk_index(current: usize, total: usize, delta: isize) -> Option<usize> {
    if total == 0 {
        return None;
    }
    let clamped = current.min(total - 1);
    if total == 1 || delta == 0 {
        return Some(clamped);
    }
    let next = if delta > 0 {
        (clamped + (delta as usize % total)) % total
    } else {
        let step = delta.unsigned_abs() % total;
        (clamped + total - step) % total
    };
    Some(next)
}

pub fn hunk_scroll_position(path: &str, hunk: &githunk_core::PatchHunk) -> DiffLinePosition {
    let (side, line) = if let Some(l) = hunk.first_new_change {
        (DiffSide::Modified, l)
    } else if let Some(l) = hunk.first_old_change {
        (DiffSide::Original, l)
    } else {
        (DiffSide::Modified, hunk.new_start.max(1))
    };
    DiffLinePosition::new(path.to_owned(), side, line)
}

#[cfg(test)]
mod diff_hunk_navigation_tests {
    use super::{hunk_scroll_position, step_hunk_index};
    use githunk_diff::DiffSide;

    #[test]
    pub(crate) fn step_hunk_index_wraps_and_clamps() {
        assert_eq!(step_hunk_index(0, 0, 1), None);
        assert_eq!(step_hunk_index(0, 1, 1), Some(0));
        assert_eq!(step_hunk_index(0, 1, -1), Some(0));
        assert_eq!(step_hunk_index(0, 3, 1), Some(1));
        assert_eq!(step_hunk_index(2, 3, 1), Some(0));
        assert_eq!(step_hunk_index(0, 3, -1), Some(2));
        assert_eq!(step_hunk_index(10, 3, 1), Some(0));
        assert_eq!(step_hunk_index(10, 3, -1), Some(1));
    }

    #[test]
    pub(crate) fn hunk_scroll_position_prefers_new_then_old_then_new_start() {
        let patch = "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,4 @@\n fn a() {}\n+fn added() {}\n fn b() {}\n@@ -10,3 +11,2 @@\n fn c() {}\n-fn removed() {}\n fn d() {}\n";
        let parsed = githunk_core::parse_single_file_patch(patch).expect("valid patch");
        assert_eq!(parsed.hunks.len(), 2);

        let pos0 = hunk_scroll_position("src/lib.rs", &parsed.hunks[0]);
        assert_eq!(pos0.side(), DiffSide::Modified);
        assert_eq!(pos0.line(), 2);

        let pos1 = hunk_scroll_position("src/lib.rs", &parsed.hunks[1]);
        assert_eq!(pos1.side(), DiffSide::Original);
        assert_eq!(pos1.line(), 11);
    }
}

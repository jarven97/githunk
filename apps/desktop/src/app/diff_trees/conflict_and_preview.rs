use super::*;

impl GitHunk {
    pub(crate) fn clear_file_preview_editor(&mut self) {
        self.file_tree_diff.file_preview_editor = None;
        self.file_tree_diff.file_preview_editor_key = None;
        *self
            .file_tree_diff
            .file_preview_editor_language
            .borrow_mut() = "plain".to_owned();
    }

    pub(crate) fn clear_conflict_editor_state(&mut self) {
        self.file_tree_diff.conflict_model_key = None;
        self.file_tree_diff.conflict_model = None;
        self.file_tree_diff.conflict_result_textarea = None;
        self.file_tree_diff._conflict_result_subscription = None;
        self.file_tree_diff.conflict_diagnostics_task = None;
        self.file_tree_diff.conflict_result_last_synced.clear();
        self.file_tree_diff
            .conflict_result_last_synced
            .shrink_to_fit();
        self.file_tree_diff.conflict_inline_editing = false;
        *self.file_tree_diff.conflict_editor_language.borrow_mut() = "plain".to_owned();
    }

    pub(crate) fn toggle_conflict_show_base(&mut self, cx: &mut Context<Self>) {
        let next = !self.file_tree_diff.conflict_show_base;
        self.file_tree_diff.conflict_show_base = next;
        self.settings_form.settings.conflict_show_base = next;
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn ensure_conflict_result_textarea(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        if let Some(editor) = self.file_tree_diff.conflict_result_textarea.clone() {
            return editor;
        }
        let conflict_language = self.file_tree_diff.conflict_editor_language.clone();
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false)
                .searchable(true);
            ui::configure_conflict_result_scrollbar(&mut state);
            ui::configure_editor_intelligence(&mut state, conflict_language);
            state
        });
        let subscription = cx.subscribe(&editor, |app, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let editor_weak = input.downgrade();
                let lang_ref = app.file_tree_diff.conflict_editor_language.clone();
                app.file_tree_diff.conflict_diagnostics_task =
                    Some(cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(ui::CONFLICT_DIAGNOSTICS_DEBOUNCE)
                            .await;
                        let _ = editor_weak.update(cx, |editor_state, cx| {
                            let lang = lang_ref.borrow().clone();
                            ui::sync_editor_diagnostics(editor_state, &lang, true);
                            cx.notify();
                        });
                    }));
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

    pub(crate) fn ensure_file_preview_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        if let Some(editor) = self.file_tree_diff.file_preview_editor.clone() {
            return editor;
        }
        let preview_language = self.file_tree_diff.file_preview_editor_language.clone();
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false)
                .searchable(true)
                .context_menu(false);
            ui::configure_editor_intelligence(&mut state, preview_language);
            state
        });
        self.file_tree_diff.file_preview_editor = Some(editor.clone());
        editor
    }

    pub(crate) fn sync_file_preview_editor_state(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<EditorState>> {
        if self.file_tree_diff.diff_blame_enabled {
            return None;
        }
        let tab = self.active_tab()?;
        let (key, path, text) = {
            let tab_ref = tab.read(cx);
            if tab_ref.center_view() != CenterView::FilePreview {
                return None;
            }
            let preview = tab_ref.file_preview()?;
            match &preview.content {
                githunk_git_core::RepoFilePreviewContent::Text {
                    text, is_markdown, ..
                } if !(*is_markdown && self.file_tree_diff.diff_markdown_preview) => (
                    (
                        tab_ref.id,
                        tab_ref.active_worktree.clone(),
                        preview.path.clone(),
                        text.as_ptr() as usize,
                        text.len(),
                    ),
                    preview.path.clone(),
                    text.clone(),
                ),
                _ => return None,
            }
        };
        let editor = self.ensure_file_preview_editor(window, cx);
        if self.file_tree_diff.file_preview_editor_key.as_ref() != Some(&key) {
            let lang = ui::detect_language(&path).unwrap_or_else(|| "plain".to_owned());
            *self
                .file_tree_diff
                .file_preview_editor_language
                .borrow_mut() = lang.clone();
            let display_text = ensure_display_trailing_newline(text.as_str()).into_owned();
            editor.update(cx, |input, cx| {
                input.set_highlighter(lang.clone(), cx);
                input.set_value(display_text, window, cx);
                ui::sync_editor_diagnostics(input, &lang, false);
            });
            self.file_tree_diff.file_preview_editor_key = Some(key);
        }
        Some(editor)
    }

    pub(crate) fn is_showing_file_preview_editor(&self, cx: &App) -> bool {
        if self.file_tree_diff.diff_blame_enabled {
            return false;
        }
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let tab_ref = tab.read(cx);
        if tab_ref.center_view() != CenterView::FilePreview {
            return false;
        }
        tab_ref.file_preview().is_some_and(|preview| {
            matches!(
                preview.content,
                githunk_git_core::RepoFilePreviewContent::Text { is_markdown, .. }
                    if !(is_markdown && self.file_tree_diff.diff_markdown_preview)
            )
        })
    }

    pub(crate) fn file_preview_selected_line_range(
        &self,
        path: &str,
        cx: &App,
    ) -> Option<DiffLineRange> {
        let editor = self.file_tree_diff.file_preview_editor.as_ref()?;
        let state = editor.read(cx);
        let range = state.selected_range();
        if range.is_empty() {
            return None;
        }
        let text = state.value();
        let (lo, hi) = super::code_context_menu::byte_range_to_line_range(
            text.as_ref(),
            range.start,
            range.end,
        );
        Some(DiffLineRange::new(
            path.to_string(),
            DiffSide::Modified,
            lo,
            hi,
        ))
    }

    pub(crate) fn sync_conflict_editor_state(
        &mut self,
        tab_id: u64,
        worktree: &Path,
        diff: &FileDiff,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = (
            tab_id,
            worktree.to_path_buf(),
            diff.path.clone(),
            diff.fingerprint,
        );
        if self.file_tree_diff.conflict_model_key.as_ref() == Some(&key)
            && self.file_tree_diff.conflict_model.is_some()
        {
            return;
        }
        let working = diff
            .conflict_stages
            .as_ref()
            .map(|s| s.working.as_str())
            .unwrap_or("");
        let model = ui::ThreeWayConflictModel::parse(working, diff.conflict_stages.as_ref());
        let has_conflicts = model.total_conflicts() > 0;
        let initial_result = model.live_result();
        let first_conflict_offset = first_conflict_marker_offset(&initial_result);
        self.file_tree_diff.conflict_model_key = Some(key);
        self.file_tree_diff.conflict_model = Some(model);
        self.file_tree_diff.conflict_inline_editing = false;
        self.file_tree_diff.conflict_result_last_synced = initial_result.clone();
        self.file_tree_diff.conflict_current_scroll = ui::ConflictPaneScroll::new();
        self.file_tree_diff.conflict_incoming_scroll = ui::ConflictPaneScroll::new();
        if has_conflicts {
            self.scroll_conflict_to_hunk(0);
        }
        let lang = ui::detect_language(&diff.path).unwrap_or_else(|| "plain".to_owned());
        *self.file_tree_diff.conflict_editor_language.borrow_mut() = lang.clone();
        self.file_tree_diff.conflict_diagnostics_task = None;
        let editor = self.ensure_conflict_result_textarea(window, cx);
        editor.update(cx, |input, cx| {
            input.set_highlighter(lang.clone(), cx);
            input.set_value(initial_result, window, cx);
            ui::sync_editor_diagnostics(input, &lang, true);
            if let Some(offset) = first_conflict_offset {
                input.set_selected_range(offset..offset, cx);
            }
        });
    }

    fn sync_conflict_textarea_from_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            self.file_tree_diff.conflict_diagnostics_task = None;
            let lang = self
                .file_tree_diff
                .conflict_editor_language
                .borrow()
                .clone();
            let textarea = self.ensure_conflict_result_textarea(window, cx);
            textarea.update(cx, |input, cx| {
                input.replace_all(text, window, cx);
                ui::sync_editor_diagnostics(input, &lang, true);
            });
        }
    }

    pub(crate) fn conflict_toggle_hunk_side(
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

    pub(crate) fn conflict_set_hunk_choice(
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

    pub(crate) fn conflict_apply_all_choice(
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

    pub(crate) fn conflict_sync_result_from_choices(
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

    pub(crate) fn conflict_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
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

    pub(crate) fn conflict_redo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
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

    pub(crate) fn save_active_resolved_conflict(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let (target, change_is_conflict, is_submodule_diff, busy) = {
            let tab_ref = tab.read(cx);
            let target = tab_ref.active_diff_target();
            let change_is_conflict = matches!(target, Some(ActiveDiff::Worktree { .. }))
                && tab_ref.selected_change().is_some_and(|c| c.is_conflict());
            let is_submodule_diff = tab_ref.diff().is_some_and(|d| d.submodule.is_some());
            (
                target,
                change_is_conflict,
                is_submodule_diff,
                tab_ref.busy.is_some(),
            )
        };
        let Some(ActiveDiff::Worktree { path }) = target else {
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

    pub(crate) fn toggle_conflict_inline_editing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub(super) fn scroll_conflict_to_hunk(&self, hunk_ix: usize) {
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

    pub(crate) fn conflict_step_unresolved(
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

    pub(crate) fn is_showing_structured_conflict(&self, cx: &App) -> bool {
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
        let is_worktree = tab_ref.selected_commit().is_none()
            && tab_ref.comparison_target().is_none()
            && tab_ref.selected_commits().is_empty();
        is_worktree
            && tab_ref.selected_change().is_some_and(|c| c.is_conflict())
            && tab_ref.diff().is_none_or(|d| d.submodule.is_none())
    }

    pub(crate) fn active_conflict_path(&self, cx: &App) -> Option<String> {
        self.active_tab().and_then(|tab| {
            tab.read(cx)
                .selected_change()
                .map(|c| c.path.display().to_string())
        })
    }

    pub(crate) fn scroll_conflict_side_to_line(
        &self,
        side: gpui_kit::component::diff::DiffSide,
        line: usize,
    ) {
        let Some(model) = self.file_tree_diff.conflict_model.as_ref() else {
            return;
        };
        let (conflict_side, scroll) = match side {
            gpui_kit::component::diff::DiffSide::Original => (
                ui::ConflictSide::Current,
                &self.file_tree_diff.conflict_current_scroll.vertical,
            ),
            gpui_kit::component::diff::DiffSide::Modified => (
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

    pub(crate) fn conflict_click_line(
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

    pub(crate) fn conflict_select_word(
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
            ui::ConflictSide::Current => gpui_kit::component::diff::DiffSide::Original,
            ui::ConflictSide::Incoming => gpui_kit::component::diff::DiffSide::Modified,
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

    pub(crate) fn set_diff_split_ratio(
        &mut self,
        ratio: f32,
        persist: bool,
        cx: &mut Context<Self>,
    ) {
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
                self.save_settings();
            }
        }
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn toggle_diff_markdown_preview(&mut self, cx: &mut Context<Self>) {
        let next = !self.file_tree_diff.diff_markdown_preview;
        self.file_tree_diff.diff_markdown_preview = next;
        self.settings_form.settings.diff_markdown_preview = next;
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn toggle_diff_full_context(
        &mut self,
        state: &Entity<DiffState>,
        cx: &mut Context<Self>,
    ) {
        let next = !self.file_tree_diff.diff_full_context;
        self.file_tree_diff.diff_full_context = next;
        let apply = |state: &Entity<DiffState>, cx: &mut Context<Self>| {
            state.update(cx, |state, cx| {
                if next {
                    state.set_context_lines(None, cx);
                    state.expand_unchanged(cx);
                } else {
                    state.set_context_lines(Some(3), cx);
                    state.collapse_unchanged(cx);
                }
            });
        };
        apply(state, cx);
        self.for_each_cached_diff_state(|s| apply(s, cx));
        self.settings_form.settings.diff_full_context = next;
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn set_diff_inline_mode(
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
        state.update(cx, |state, cx| state.set_inline_unit(unit, cx));
        self.for_each_cached_diff_state(|s| {
            s.update(cx, |s, cx| s.set_inline_unit(unit, cx));
        });
        self.settings_form.settings.diff_inline_mode = mode;
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn set_active_hunk_index(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.file_tree_diff.active_hunk_index != index {
            self.file_tree_diff.active_hunk_index = index;
            cx.notify();
        }
    }

    pub(crate) fn diff_step_hunk(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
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
            let is_worktree = matches!(target, Some(ActiveDiff::Worktree { .. }));
            let is_conflict_editor = is_worktree
                && tab_ref.selected_change().is_some_and(|c| c.is_conflict())
                && self.file_tree_diff.conflict_model.is_some();
            (target, active_diff, is_conflict_editor)
        };
        if is_conflict_editor {
            return false;
        }
        let Some(diff) = active_diff.as_ref() else {
            return false;
        };
        let Some(parsed) = githunk_git_core::parse_single_file_patch(&diff.patch) else {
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

    pub(crate) fn diff_active_hunk_action(
        &mut self,
        kind: PartialPatchKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let (patch_str, change_is_staged) = {
            let tab_ref = tab.read(cx);
            if tab_ref.center_view() != CenterView::Diff || tab_ref.busy.is_some() {
                return false;
            }
            let Some(ActiveDiff::Worktree { .. }) = tab_ref.active_diff_target() else {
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
            (Arc::clone(&diff.patch), change.is_staged())
        };
        let valid_for_stage_state = match kind {
            PartialPatchKind::Stage | PartialPatchKind::Discard => !change_is_staged,
            PartialPatchKind::Unstage => change_is_staged,
        };
        if !valid_for_stage_state {
            return false;
        }
        let Some(parsed) = githunk_git_core::parse_single_file_patch(&patch_str) else {
            return false;
        };
        if parsed.hunks.is_empty() {
            return false;
        }
        let hunk_idx = self
            .file_tree_diff
            .active_hunk_index
            .min(parsed.hunks.len() - 1);
        let Some(hunk_patch) = githunk_git_core::build_hunk_patch(&parsed, hunk_idx) else {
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

    pub(crate) fn apply_partial_patch(
        &mut self,
        patch: String,
        kind: PartialPatchKind,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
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
        let cli = self.cli.clone();
        let app = cx.entity();
        let patch_bytes = patch.into_bytes();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::Interactive,
                move || {
                    githunk_executor::MutationGate::global().with_write(&context.common_dir, || {
                        match kind {
                            PartialPatchKind::Stage => {
                                githunk_git_core::stage_patch(&cli, &context, &patch_bytes)
                            }
                            PartialPatchKind::Unstage => {
                                githunk_git_core::unstage_patch(&cli, &context, &patch_bytes)
                            }
                            PartialPatchKind::Discard => {
                                githunk_git_core::discard_patch(&cli, &context, &patch_bytes)
                            }
                        }
                    })
                },
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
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
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                }
            });
        })
        .detach();
    }
}

pub(crate) fn step_hunk_index(current: usize, total: usize, delta: isize) -> Option<usize> {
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

pub(crate) fn hunk_scroll_position(
    path: &str,
    hunk: &githunk_git_core::PatchHunk,
) -> DiffLinePosition {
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
    use gpui_kit::component::diff::DiffSide;

    #[test]
    fn step_hunk_index_wraps_and_clamps() {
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
    fn hunk_scroll_position_prefers_new_then_old_then_new_start() {
        let patch = "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,4 @@\n fn a() {}\n+fn added() {}\n fn b() {}\n@@ -10,3 +11,2 @@\n fn c() {}\n-fn removed() {}\n fn d() {}\n";
        let parsed = githunk_git_core::parse_single_file_patch(patch).expect("valid patch");
        assert_eq!(parsed.hunks.len(), 2);

        let pos0 = hunk_scroll_position("src/lib.rs", &parsed.hunks[0]);
        assert_eq!(pos0.side(), DiffSide::Modified);
        assert_eq!(pos0.line(), 2);

        let pos1 = hunk_scroll_position("src/lib.rs", &parsed.hunks[1]);
        assert_eq!(pos1.side(), DiffSide::Original);
        assert_eq!(pos1.line(), 11);
    }
}

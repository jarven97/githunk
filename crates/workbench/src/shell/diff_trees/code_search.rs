use super::*;

impl AppShell {
    pub fn focused_diff_search_side(&self, window: &Window, cx: &App) -> Option<DiffSide> {
        if self
            .search_inputs
            .diff_search_left_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            Some(DiffSide::Original)
        } else if self
            .search_inputs
            .diff_search_right_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            Some(DiffSide::Modified)
        } else {
            None
        }
    }

    pub fn focused_editor_search(&self, window: &Window, cx: &App) -> bool {
        self.search_inputs.editor_search_open
            && self
                .search_inputs
                .editor_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }

    fn active_editor_for_target(
        &self,
        target: EditorSearchTarget,
        cx: &App,
    ) -> Option<Entity<EditorState>> {
        match target {
            EditorSearchTarget::ConflictResult if self.is_showing_structured_conflict(cx) => {
                self.file_tree_diff.conflict_result_textarea.clone()
            }
            EditorSearchTarget::FilePreview if self.is_showing_file_preview_editor(cx) => {
                self.file_tree_diff.file_preview_editor.clone()
            }
            _ => None,
        }
    }

    pub fn open_editor_search(
        &mut self,
        target: EditorSearchTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_editor_for_target(target, cx) else {
            return;
        };
        let selected = editor.read(cx).selected_text().to_string();
        if let Some(term) = ui::normalize_selection_term(&selected) {
            let term = term.to_owned();
            self.search_inputs
                .editor_search_input
                .update(cx, |input, cx| input.set_value(term, window, cx));
        }
        let query = self
            .search_inputs
            .editor_search_input
            .read(cx)
            .value()
            .to_string();
        let case_insensitive = !self.search_inputs.editor_search_case_sensitive;
        let whole_word = self.search_inputs.editor_search_whole_word;
        editor.update(cx, |state, cx| {
            state.set_search_whole_word(whole_word, cx);
            state.set_search_query(query, case_insensitive, cx);
        });
        self.search_inputs.editor_search_open = true;
        self.search_inputs.editor_search_target = target;
        let input = self.search_inputs.editor_search_input.clone();
        Self::focus_and_select_all_input(input, window, cx);
        cx.notify();
    }

    pub fn close_editor_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search_inputs.editor_search_open {
            return;
        }
        let target = self.search_inputs.editor_search_target;
        self.search_inputs.editor_search_open = false;
        self.search_inputs.editor_search_target = EditorSearchTarget::None;
        self.search_inputs.editor_search_debounce_gen = self
            .search_inputs
            .editor_search_debounce_gen
            .wrapping_add(1);
        if let Some(editor) = self.active_editor_for_target(target, cx) {
            editor.update(cx, |state, cx| state.close_search(cx));
            editor.read(cx).focus_handle(cx).focus(window, cx);
        } else {
            self.focus_handle.focus(window, cx);
        }
        self.file_tree_diff
            .diff_center_view
            .update(cx, |_, cx| cx.notify());
    }

    fn apply_editor_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        if !self.search_inputs.editor_search_open {
            return;
        }
        let target = self.search_inputs.editor_search_target;
        let case_insensitive = !self.search_inputs.editor_search_case_sensitive;
        if let Some(editor) = self.active_editor_for_target(target, cx) {
            editor.update(cx, |state, cx| {
                state.set_search_query(query, case_insensitive, cx);
            });
            self.file_tree_diff
                .diff_center_view
                .update(cx, |_, cx| cx.notify());
        }
    }

    pub fn set_editor_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        const EDITOR_SEARCH_DEBOUNCE_MS: u64 = 150;
        if !self.search_inputs.editor_search_open {
            return;
        }
        self.search_inputs.editor_search_debounce_gen = self
            .search_inputs
            .editor_search_debounce_gen
            .wrapping_add(1);
        let debounce_gen = self.search_inputs.editor_search_debounce_gen;
        if cfg!(any(test, feature = "test-support")) || query.is_empty() {
            self.apply_editor_search_query(query, cx);
            return;
        }
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(EDITOR_SEARCH_DEBOUNCE_MS))
                .await;
            app.update(cx, |app, cx| {
                if app.search_inputs.editor_search_debounce_gen == debounce_gen {
                    app.apply_editor_search_query(query, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn toggle_editor_search_case(&mut self, cx: &mut Context<Self>) {
        self.search_inputs.editor_search_case_sensitive =
            !self.search_inputs.editor_search_case_sensitive;
        self.search_inputs.editor_search_debounce_gen = self
            .search_inputs
            .editor_search_debounce_gen
            .wrapping_add(1);
        let query = self
            .search_inputs
            .editor_search_input
            .read(cx)
            .value()
            .to_string();
        self.apply_editor_search_query(query, cx);
    }

    pub fn toggle_editor_search_word(&mut self, cx: &mut Context<Self>) {
        self.search_inputs.editor_search_whole_word = !self.search_inputs.editor_search_whole_word;
        let whole_word = self.search_inputs.editor_search_whole_word;
        let target = self.search_inputs.editor_search_target;
        if let Some(editor) = self.active_editor_for_target(target, cx) {
            editor.update(cx, |state, cx| {
                state.set_search_whole_word(whole_word, cx);
            });
            self.file_tree_diff
                .diff_center_view
                .update(cx, |_, cx| cx.notify());
        }
    }

    pub fn step_editor_search(&mut self, forward: bool, cx: &mut Context<Self>) {
        let target = self.search_inputs.editor_search_target;
        if let Some(editor) = self.active_editor_for_target(target, cx) {
            editor.update(cx, |state, cx| {
                if forward {
                    state.next_search_match(cx);
                } else {
                    state.previous_search_match(cx);
                }
            });
            self.file_tree_diff
                .diff_center_view
                .update(cx, |_, cx| cx.notify());
        }
    }

    pub(crate) fn build_editor_search_overlay(
        &self,
        target: EditorSearchTarget,
        colors: gpui_kit::component::ThemeColor,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !self.search_inputs.editor_search_open
            || self.search_inputs.editor_search_target != target
        {
            return None;
        }
        let editor = self.active_editor_for_target(target, cx)?;
        let (match_count, active_index) = {
            let matcher = &editor.read(cx).search_session().matcher;
            let len = matcher.len();
            let ix = (!matcher.is_empty()).then(|| matcher.current_match_index());
            (len, ix)
        };
        let id_prefix = match target {
            EditorSearchTarget::ConflictResult => "conflict-result",
            EditorSearchTarget::FilePreview => "file-preview",
            EditorSearchTarget::None => return None,
        };
        let app_weak = cx.weak_entity();
        Some(ui::render_editor_search_overlay(
            ui::EditorSearchBarProps {
                id_prefix,
                input: self.search_inputs.editor_search_input.clone(),
                case_sensitive: self.search_inputs.editor_search_case_sensitive,
                whole_word: self.search_inputs.editor_search_whole_word,
                match_count,
                active_index,
            },
            ui::EditorSearchBarCallbacks {
                on_toggle_case_sensitive: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, cx| {
                        app.update(cx, |app, cx| app.toggle_editor_search_case(cx))
                            .ok();
                    }
                }),
                on_toggle_whole_word: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, cx| {
                        app.update(cx, |app, cx| app.toggle_editor_search_word(cx))
                            .ok();
                    }
                }),
                on_step: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |forward, _, cx| {
                        app.update(cx, |app, cx| app.step_editor_search(forward, cx))
                            .ok();
                    }
                }),
                on_close: std::rc::Rc::new(move |window, cx| {
                    app_weak
                        .update(cx, |app, cx| app.close_editor_search(window, cx))
                        .ok();
                }),
            },
            colors,
        ))
    }

    pub fn open_diff_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_showing_text_diff(cx) {
            return;
        }
        if self.is_showing_file_preview_editor(cx) {
            if self.sync_file_preview_editor_state(window, cx).is_some() {
                self.open_editor_search(EditorSearchTarget::FilePreview, window, cx);
            }
            return;
        }
        if self.is_showing_structured_conflict(cx) {
            let result_focused = self
                .file_tree_diff
                .conflict_result_textarea
                .as_ref()
                .is_some_and(|editor| editor.read(cx).focus_handle(cx).is_focused(window));
            let inline_editing = self.file_tree_diff.conflict_view_mode
                == githunk_ui::settings::ConflictViewMode::Inline
                && self.file_tree_diff.conflict_inline_editing;
            if result_focused || inline_editing {
                self.open_editor_search(EditorSearchTarget::ConflictResult, window, cx);
                return;
            }
            if let (Some(path), Some(model)) = (
                self.active_conflict_path(cx),
                self.file_tree_diff.conflict_model.as_ref(),
            ) {
                self.search_inputs
                    .diff_search
                    .sync_for_conflict_model(&path, model);
                let preferred_side = self
                    .focused_diff_search_side(window, cx)
                    .or_else(|| {
                        self.search_inputs
                            .diff_search
                            .last_pointer_pos
                            .as_ref()
                            .map(|(p, _)| p.side())
                    })
                    .unwrap_or(self.search_inputs.diff_search.active_side);
                let target_side = self
                    .search_inputs
                    .diff_search
                    .resolve_target_side(preferred_side, DiffMode::Split);
                self.search_inputs.diff_search.active_side = target_side;
                self.search_inputs
                    .diff_search
                    .side_state_mut(target_side)
                    .open = true;
                let seed = self.search_inputs.diff_search.selection_term.clone();
                if !seed.is_empty() {
                    self.search_inputs
                        .diff_search
                        .side_state_mut(target_side)
                        .query = seed.clone();
                    let input = match target_side {
                        DiffSide::Original => &self.search_inputs.diff_search_left_input,
                        DiffSide::Modified => &self.search_inputs.diff_search_right_input,
                    };
                    input.update(cx, |input, cx| input.set_value(seed, window, cx));
                }
                self.search_inputs.diff_search.recompute_search_side(
                    target_side,
                    DiffMode::Split,
                    &[],
                );
                if let Some(pos) = self
                    .search_inputs
                    .diff_search
                    .side_state(target_side)
                    .active_match_position()
                {
                    self.search_inputs.diff_search.viewport_anchor_line = Some(pos.line());
                    self.scroll_conflict_side_to_line(pos.side(), pos.line());
                }
                let target_input = match target_side {
                    DiffSide::Original => self.search_inputs.diff_search_left_input.clone(),
                    DiffSide::Modified => self.search_inputs.diff_search_right_input.clone(),
                };
                Self::focus_and_select_all_input(target_input, window, cx);
                cx.notify();
                return;
            }
        }
        let patch = self.active_diff_patch(cx);
        let blame_enabled = self.file_tree_diff.diff_blame_enabled;
        let target_side = if let Some(state) = self.active_diff_state(cx) {
            let mode = if blame_enabled {
                DiffMode::Unified
            } else {
                state.read(cx).mode()
            };
            let (selected_side_hint, seed_term) = {
                let diff_ref = state.read(cx);
                let files = diff_ref.files();
                let fp = ui::files_fingerprint_fast(files, patch.as_deref().map(String::as_str));
                self.search_inputs.diff_search.sync_for_files(
                    fp,
                    mode,
                    patch.as_deref().map(String::as_str),
                    files,
                );
                let side_hint = diff_ref.selected_lines().map(|r| r.side());
                let seed = diff_ref.with_selected_text(|selected| {
                    ui::normalize_selection_term(selected).map(str::to_owned)
                });
                (side_hint, seed)
            };

            let preferred_side = self
                .focused_diff_search_side(window, cx)
                .or(selected_side_hint)
                .or_else(|| {
                    self.search_inputs
                        .diff_search
                        .last_pointer_pos
                        .as_ref()
                        .map(|(p, _)| p.side())
                })
                .unwrap_or(self.search_inputs.diff_search.active_side);
            let target_side = self
                .search_inputs
                .diff_search
                .resolve_target_side(preferred_side, mode);
            let was_open = self.search_inputs.diff_search.side_state(target_side).open;
            self.search_inputs.diff_search.active_side = target_side;
            self.search_inputs
                .diff_search
                .side_state_mut(target_side)
                .open = true;

            let mut reset_active = !was_open;
            if let Some(term) = seed_term {
                let side_state = self.search_inputs.diff_search.side_state_mut(target_side);
                if side_state.query != term {
                    reset_active = true;
                }
                side_state.query = term.clone();
                let input = match target_side {
                    DiffSide::Original => &self.search_inputs.diff_search_left_input,
                    DiffSide::Modified => &self.search_inputs.diff_search_right_input,
                };
                input.update(cx, |input, cx| {
                    input.set_value(term, window, cx);
                });
            }
            if reset_active {
                self.search_inputs
                    .diff_search
                    .side_state_mut(target_side)
                    .active_index = None;
            }

            self.recompute_and_scroll_diff_search(target_side, cx);
            target_side
        } else {
            DiffSide::Modified
        };

        let target_input = match target_side {
            DiffSide::Original => self.search_inputs.diff_search_left_input.clone(),
            DiffSide::Modified => self.search_inputs.diff_search_right_input.clone(),
        };
        Self::focus_and_select_all_input(target_input, window, cx);
        cx.notify();
    }

    pub fn toggle_diff_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_inputs.editor_search_open {
            self.close_editor_search(window, cx);
            return;
        }
        if self.is_showing_file_preview_editor(cx) {
            self.open_editor_search(EditorSearchTarget::FilePreview, window, cx);
            return;
        }
        if self.search_inputs.diff_search.is_any_open() {
            self.close_all_diff_searches(window, cx);
        } else {
            self.open_diff_search(window, cx);
        }
    }

    pub fn close_diff_search_side(
        &mut self,
        side: DiffSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side_state = self.search_inputs.diff_search.side_state_mut(side);
        if !side_state.open {
            return;
        }
        side_state.open = false;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn close_focused_diff_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focused_editor_search(window, cx) {
            self.close_editor_search(window, cx);
        } else if let Some(side) = self.focused_diff_search_side(window, cx) {
            self.close_diff_search_side(side, window, cx);
        } else {
            self.close_all_diff_searches(window, cx);
        }
    }

    pub fn close_all_diff_searches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_inputs.editor_search_open {
            self.close_editor_search(window, cx);
        }
        if !self.search_inputs.diff_search.is_any_open() {
            return;
        }
        self.search_inputs.diff_search.left.open = false;
        self.search_inputs.diff_search.right.open = false;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn set_diff_search_query(&mut self, side: DiffSide, query: String, cx: &mut Context<Self>) {
        const DIFF_SEARCH_DEBOUNCE_MS: u64 = 200;
        if self.search_inputs.diff_search.side_state(side).query == query {
            return;
        }
        let state = self.search_inputs.diff_search.side_state_mut(side);
        state.query = query.clone();
        state.active_index = None;
        let side_ix = match side {
            DiffSide::Original => 0,
            DiffSide::Modified => 1,
        };
        self.search_inputs.diff_search_debounce_gen[side_ix] =
            self.search_inputs.diff_search_debounce_gen[side_ix].wrapping_add(1);
        let debounce_gen = self.search_inputs.diff_search_debounce_gen[side_ix];
        if cfg!(any(test, feature = "test-support")) || query.is_empty() {
            self.search_inputs.diff_search_pending[side_ix] = false;
            self.recompute_and_scroll_diff_search(side, cx);
            return;
        }
        self.search_inputs.diff_search_pending[side_ix] = true;
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(DIFF_SEARCH_DEBOUNCE_MS))
                .await;
            app.update(cx, |app, cx| {
                if app.search_inputs.diff_search_debounce_gen[side_ix] == debounce_gen {
                    app.recompute_and_scroll_diff_search(side, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn toggle_diff_search_case(&mut self, side: DiffSide, cx: &mut Context<Self>) {
        let opts = &mut self.search_inputs.diff_search.side_state_mut(side).options;
        opts.case_sensitive = !opts.case_sensitive;
        self.recompute_and_scroll_diff_search(side, cx);
    }

    pub fn toggle_diff_search_word(&mut self, side: DiffSide, cx: &mut Context<Self>) {
        let opts = &mut self.search_inputs.diff_search.side_state_mut(side).options;
        opts.whole_word = !opts.whole_word;
        self.recompute_and_scroll_diff_search(side, cx);
    }

    pub fn toggle_diff_search_regex(&mut self, side: DiffSide, cx: &mut Context<Self>) {
        let opts = &mut self.search_inputs.diff_search.side_state_mut(side).options;
        opts.regex = !opts.regex;
        self.recompute_and_scroll_diff_search(side, cx);
    }

    pub(crate) fn recompute_and_scroll_diff_search(
        &mut self,
        side: DiffSide,
        cx: &mut Context<Self>,
    ) {
        let side_ix = match side {
            DiffSide::Original => 0,
            DiffSide::Modified => 1,
        };
        self.search_inputs.diff_search_pending[side_ix] = false;
        if self.is_showing_structured_conflict(cx)
            && let (Some(path), Some(model)) = (
                self.active_conflict_path(cx),
                self.file_tree_diff.conflict_model.as_ref(),
            )
        {
            self.search_inputs
                .diff_search
                .sync_for_conflict_model(&path, model);
            self.search_inputs
                .diff_search
                .recompute_search_side(side, DiffMode::Split, &[]);
            if let Some(pos) = self
                .search_inputs
                .diff_search
                .side_state(side)
                .active_match_position()
            {
                self.search_inputs.diff_search.viewport_anchor_line = Some(pos.line());
                self.scroll_conflict_side_to_line(pos.side(), pos.line());
            }
            self.file_tree_diff
                .diff_center_view
                .update(cx, |_, cx| cx.notify());
            return;
        }
        let patch = self.active_diff_patch(cx);
        let blame_enabled = self.file_tree_diff.diff_blame_enabled;
        if let Some(state) = self.active_diff_state(cx) {
            const ASYNC_DIFF_SEARCH_LINES: usize = 5_000;
            let async_search_job = {
                let diff_ref = state.read(cx);
                let mode = if blame_enabled {
                    DiffMode::Unified
                } else {
                    diff_ref.mode()
                };
                let files = diff_ref.files();
                let fp = ui::files_fingerprint_fast(files, patch.as_deref().map(String::as_str));
                self.search_inputs.diff_search.sync_for_files(
                    fp,
                    mode,
                    patch.as_deref().map(String::as_str),
                    files,
                );
                let query = self
                    .search_inputs
                    .diff_search
                    .side_state(side)
                    .query
                    .clone();
                let options = self.search_inputs.diff_search.side_state(side).options;
                let total_lines = self
                    .search_inputs
                    .diff_search
                    .prepare_side_lines_count(files);
                if !cfg!(any(test, feature = "test-support"))
                    && !query.is_empty()
                    && total_lines > ASYNC_DIFF_SEARCH_LINES
                {
                    let side_filter = (mode == DiffMode::Split).then_some(side);
                    Some((
                        fp,
                        query,
                        options,
                        side_filter,
                        self.search_inputs.diff_search.side_lines.clone(),
                    ))
                } else {
                    self.search_inputs
                        .diff_search
                        .recompute_search_side_anchored(side, mode, files, |pos| {
                            diff_ref.is_position_at_or_after_viewport_top(pos)
                        });
                    None
                }
            };
            if let Some((fp, query, options, side_filter, side_lines)) = async_search_job {
                self.search_inputs.diff_search_debounce_gen[side_ix] =
                    self.search_inputs.diff_search_debounce_gen[side_ix].wrapping_add(1);
                let req_gen = self.search_inputs.diff_search_debounce_gen[side_ix];
                let app = cx.weak_entity();
                cx.spawn(async move |_, cx| {
                    let (matches, regex_error) =
                        run_on_compute_pool(cx.background_executor(), move || {
                            githunk_diff::search::find_matches(
                                &[],
                                &side_lines,
                                &query,
                                options,
                                side_filter,
                            )
                        })
                        .await;
                    let _ = app.update(cx, |app, cx| {
                        if app.search_inputs.diff_search_debounce_gen[side_ix] != req_gen
                            || app.search_inputs.diff_search.file_fingerprint != fp
                        {
                            return;
                        }
                        {
                            let diff_ref = state.read(cx);
                            app.search_inputs.diff_search.apply_search_results_anchored(
                                side,
                                matches,
                                regex_error,
                                |pos| diff_ref.is_position_at_or_after_viewport_top(pos),
                            );
                        }
                        if let Some(pos) = app
                            .search_inputs
                            .diff_search
                            .side_state(side)
                            .active_match_position()
                        {
                            app.search_inputs.diff_search.viewport_anchor_line = Some(pos.line());
                            if blame_enabled {
                                app.file_tree_diff.blame_scroll.scroll_to_item(
                                    pos.line().saturating_sub(1),
                                    ScrollStrategy::Center,
                                );
                            } else {
                                state.update(cx, |state, cx| {
                                    state.scroll_to_line_if_needed(pos, cx)
                                });
                            }
                        }
                        app.file_tree_diff
                            .diff_center_view
                            .update(cx, |_, cx| cx.notify());
                    });
                })
                .detach();
                return;
            }
            if let Some(pos) = self
                .search_inputs
                .diff_search
                .side_state(side)
                .active_match_position()
            {
                self.search_inputs.diff_search.viewport_anchor_line = Some(pos.line());
                if blame_enabled {
                    self.file_tree_diff
                        .blame_scroll
                        .scroll_to_item(pos.line().saturating_sub(1), ScrollStrategy::Center);
                } else {
                    state.update(cx, |state, cx| state.scroll_to_line_if_needed(pos, cx));
                }
            }
        }
        self.file_tree_diff
            .diff_center_view
            .update(cx, |_, cx| cx.notify());
    }

    pub fn step_diff_search_side(&mut self, side: DiffSide, forward: bool, cx: &mut Context<Self>) {
        let side_ix = match side {
            DiffSide::Original => 0,
            DiffSide::Modified => 1,
        };
        if self.search_inputs.diff_search_pending[side_ix] {
            self.search_inputs.diff_search_debounce_gen[side_ix] =
                self.search_inputs.diff_search_debounce_gen[side_ix].wrapping_add(1);
            self.recompute_and_scroll_diff_search(side, cx);
            return;
        }
        if let Some(pos) = self
            .search_inputs
            .diff_search
            .step_search_side(side, forward)
        {
            self.search_inputs.diff_search.viewport_anchor_line = Some(pos.line());
            if self.is_showing_structured_conflict(cx) {
                self.scroll_conflict_side_to_line(pos.side(), pos.line());
            } else if self.file_tree_diff.diff_blame_enabled {
                self.file_tree_diff
                    .blame_scroll
                    .scroll_to_item(pos.line().saturating_sub(1), ScrollStrategy::Center);
            } else if let Some(state) = self.active_diff_state(cx) {
                state.update(cx, |state, cx| state.scroll_to_line_if_needed(pos, cx));
            }
            cx.notify();
        }
    }

    pub fn step_focused_diff_search(
        &mut self,
        forward: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.focused_editor_search(window, cx) {
            self.step_editor_search(forward, cx);
            return;
        }
        let side = self
            .focused_diff_search_side(window, cx)
            .unwrap_or(self.search_inputs.diff_search.active_side);
        self.step_diff_search_side(side, forward, cx);
    }

    pub fn diff_select_next_occurrence(&mut self, cx: &mut Context<Self>) {
        if !self.is_showing_text_diff(cx) {
            return;
        }
        if self.is_showing_structured_conflict(cx)
            && let (Some(path), Some(model)) = (
                self.active_conflict_path(cx),
                self.file_tree_diff.conflict_model.as_ref(),
            )
        {
            self.search_inputs
                .diff_search
                .sync_for_conflict_model(&path, model);
            let selected = self.search_inputs.diff_search.selection_term.clone();
            let (changed, scroll_pos) = self.search_inputs.diff_search.select_next_occurrence(
                &selected,
                None,
                DiffMode::Split,
                &[],
            );
            if changed {
                if let Some(pos) = scroll_pos {
                    self.scroll_conflict_side_to_line(pos.side(), pos.line());
                }
                cx.notify();
            }
            return;
        }
        let patch = self.active_diff_patch(cx);
        let Some(state) = self.active_diff_state(cx) else {
            return;
        };
        let (changed, scroll_pos) = {
            let diff_ref = state.read(cx);
            let mode = diff_ref.mode();
            let selected_side_hint = diff_ref.selected_lines().map(|r| r.side());
            let files = diff_ref.files();
            let fp = ui::files_fingerprint_fast(files, patch.as_deref().map(String::as_str));
            self.search_inputs.diff_search.sync_for_files(
                fp,
                mode,
                patch.as_deref().map(String::as_str),
                files,
            );
            diff_ref.with_selected_text(|selected| {
                self.search_inputs.diff_search.select_next_occurrence(
                    selected,
                    selected_side_hint,
                    mode,
                    files,
                )
            })
        };
        if changed {
            if let Some(pos) = scroll_pos {
                state.update(cx, |state, cx| state.scroll_to_line_if_needed(pos, cx));
            }
            self.file_tree_diff
                .diff_center_view
                .update(cx, |_, cx| cx.notify());
        }
    }

    pub fn clear_diff_multi_selection(&mut self, cx: &mut Context<Self>) {
        if self.search_inputs.diff_search.clear_multi_selection() {
            cx.notify();
        }
    }
}

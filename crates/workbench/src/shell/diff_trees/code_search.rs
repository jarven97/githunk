use super::*;

impl AppShell {
    pub fn focused_diff_search_side(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<gpui_kit::component::diff::DiffSide> {
        if self
            .search_inputs
            .diff_search_left_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            Some(gpui_kit::component::diff::DiffSide::Original)
        } else if self
            .search_inputs
            .diff_search_right_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            Some(gpui_kit::component::diff::DiffSide::Modified)
        } else {
            None
        }
    }

    pub fn open_diff_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_showing_text_diff(cx) {
            return;
        }
        if self.is_showing_file_preview_editor(cx) {
            if let Some(editor) = self.sync_file_preview_editor_state(window, cx) {
                editor.read(cx).focus_handle(cx).focus(window, cx);
                window.dispatch_action(Box::new(gpui_kit::component::input::Search), cx);
            }
            return;
        }
        if self.is_showing_structured_conflict(cx) {
            if let Some(editor) = self.file_tree_diff.conflict_result_textarea.as_ref()
                && editor.read(cx).focus_handle(cx).is_focused(window)
            {
                window.dispatch_action(Box::new(gpui_kit::component::input::Search), cx);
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
                        gpui_kit::component::diff::DiffSide::Original => {
                            &self.search_inputs.diff_search_left_input
                        }
                        gpui_kit::component::diff::DiffSide::Modified => {
                            &self.search_inputs.diff_search_right_input
                        }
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
                    gpui_kit::component::diff::DiffSide::Original => {
                        self.search_inputs.diff_search_left_input.clone()
                    }
                    gpui_kit::component::diff::DiffSide::Modified => {
                        self.search_inputs.diff_search_right_input.clone()
                    }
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
            let fp = ui::files_fingerprint_fast(
                state.read(cx).files(),
                patch.as_deref().map(String::as_str),
            );
            let files = state.read(cx).files().to_vec();
            self.search_inputs.diff_search.sync_for_files(
                fp,
                mode,
                patch.as_deref().map(String::as_str),
                &files,
            );

            let preferred_side = self
                .focused_diff_search_side(window, cx)
                .or_else(|| state.read(cx).selected_lines().map(|r| r.side()))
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
            self.search_inputs.diff_search.active_side = target_side;
            self.search_inputs
                .diff_search
                .side_state_mut(target_side)
                .open = true;

            let selected = state.read(cx).selected_text(cx);
            if let Some(term) = ui::normalize_selection_term(&selected) {
                let term = term.to_owned();
                self.search_inputs
                    .diff_search
                    .side_state_mut(target_side)
                    .query = term.clone();
                let input = match target_side {
                    gpui_kit::component::diff::DiffSide::Original => {
                        &self.search_inputs.diff_search_left_input
                    }
                    gpui_kit::component::diff::DiffSide::Modified => {
                        &self.search_inputs.diff_search_right_input
                    }
                };
                input.update(cx, |input, cx| {
                    input.set_value(term, window, cx);
                });
            }

            self.search_inputs
                .diff_search
                .recompute_search_side(target_side, mode, &files);
            if let Some(pos) = self
                .search_inputs
                .diff_search
                .side_state(target_side)
                .active_match_position()
                && self
                    .search_inputs
                    .diff_search
                    .should_scroll_to_line(pos.line())
            {
                self.search_inputs.diff_search.viewport_anchor_line = Some(pos.line());
                if blame_enabled {
                    self.file_tree_diff
                        .blame_scroll
                        .scroll_to_item(pos.line().saturating_sub(1), ScrollStrategy::Center);
                } else {
                    state.update(cx, |state, cx| state.scroll_to_line(pos, cx));
                }
            }
            target_side
        } else {
            gpui_kit::component::diff::DiffSide::Modified
        };

        let target_input = match target_side {
            gpui_kit::component::diff::DiffSide::Original => {
                self.search_inputs.diff_search_left_input.clone()
            }
            gpui_kit::component::diff::DiffSide::Modified => {
                self.search_inputs.diff_search_right_input.clone()
            }
        };
        Self::focus_and_select_all_input(target_input, window, cx);
        cx.notify();
    }

    pub fn toggle_diff_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_showing_file_preview_editor(cx) {
            self.open_diff_search(window, cx);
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
        side: gpui_kit::component::diff::DiffSide,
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
        if let Some(side) = self.focused_diff_search_side(window, cx) {
            self.close_diff_search_side(side, window, cx);
        } else {
            self.close_all_diff_searches(window, cx);
        }
    }

    pub fn close_all_diff_searches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search_inputs.diff_search.is_any_open() {
            return;
        }
        self.search_inputs.diff_search.left.open = false;
        self.search_inputs.diff_search.right.open = false;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn set_diff_search_query(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        query: String,
        cx: &mut Context<Self>,
    ) {
        const DIFF_SEARCH_DEBOUNCE_MS: u64 = 200;
        if self.search_inputs.diff_search.side_state(side).query == query {
            return;
        }
        let state = self.search_inputs.diff_search.side_state_mut(side);
        state.query = query.clone();
        state.active_index = None;
        let side_ix = match side {
            gpui_kit::component::diff::DiffSide::Original => 0,
            gpui_kit::component::diff::DiffSide::Modified => 1,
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

    pub fn toggle_diff_search_case(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        cx: &mut Context<Self>,
    ) {
        let opts = &mut self.search_inputs.diff_search.side_state_mut(side).options;
        opts.case_sensitive = !opts.case_sensitive;
        self.recompute_and_scroll_diff_search(side, cx);
    }

    pub fn toggle_diff_search_word(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        cx: &mut Context<Self>,
    ) {
        let opts = &mut self.search_inputs.diff_search.side_state_mut(side).options;
        opts.whole_word = !opts.whole_word;
        self.recompute_and_scroll_diff_search(side, cx);
    }

    pub fn toggle_diff_search_regex(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        cx: &mut Context<Self>,
    ) {
        let opts = &mut self.search_inputs.diff_search.side_state_mut(side).options;
        opts.regex = !opts.regex;
        self.recompute_and_scroll_diff_search(side, cx);
    }

    pub(crate) fn recompute_and_scroll_diff_search(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        cx: &mut Context<Self>,
    ) {
        let side_ix = match side {
            gpui_kit::component::diff::DiffSide::Original => 0,
            gpui_kit::component::diff::DiffSide::Modified => 1,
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
            cx.notify();
            return;
        }
        let patch = self.active_diff_patch(cx);
        let blame_enabled = self.file_tree_diff.diff_blame_enabled;
        if let Some(state) = self.active_diff_state(cx) {
            let mode = if blame_enabled {
                DiffMode::Unified
            } else {
                state.read(cx).mode()
            };
            let fp = ui::files_fingerprint_fast(
                state.read(cx).files(),
                patch.as_deref().map(String::as_str),
            );
            let files = state.read(cx).files().to_vec();
            self.search_inputs.diff_search.sync_for_files(
                fp,
                mode,
                patch.as_deref().map(String::as_str),
                &files,
            );
            self.search_inputs
                .diff_search
                .recompute_search_side(side, mode, &files);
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
                    state.update(cx, |state, cx| state.scroll_to_line(pos, cx));
                }
            }
        }
        cx.notify();
    }

    pub fn step_diff_search_side(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        forward: bool,
        cx: &mut Context<Self>,
    ) {
        let side_ix = match side {
            gpui_kit::component::diff::DiffSide::Original => 0,
            gpui_kit::component::diff::DiffSide::Modified => 1,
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
                state.update(cx, |state, cx| state.scroll_to_line(pos, cx));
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
        let mode = state.read(cx).mode();
        let selected = state.read(cx).selected_text(cx);
        let selected_side_hint = state.read(cx).selected_lines().map(|r| r.side());
        let fp = ui::files_fingerprint_fast(
            state.read(cx).files(),
            patch.as_deref().map(String::as_str),
        );
        let files = state.read(cx).files().to_vec();
        self.search_inputs.diff_search.sync_for_files(
            fp,
            mode,
            patch.as_deref().map(String::as_str),
            &files,
        );
        let (changed, scroll_pos) = self.search_inputs.diff_search.select_next_occurrence(
            &selected,
            selected_side_hint,
            mode,
            &files,
        );
        if changed {
            if let Some(pos) = scroll_pos {
                state.update(cx, |state, cx| state.scroll_to_line(pos, cx));
            }
            cx.notify();
        }
    }

    pub fn clear_diff_multi_selection(&mut self, cx: &mut Context<Self>) {
        if self.search_inputs.diff_search.clear_multi_selection() {
            cx.notify();
        }
    }
}

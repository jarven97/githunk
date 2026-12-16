use super::*;

impl GitHunk {
    pub(crate) fn peek_active_diff_state(&self, cx: &App) -> Option<Entity<DiffState>> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let id = tab_ref.id;
        let worktree = tab_ref.active_worktree.clone();
        match tab_ref.center_view() {
            CenterView::Diff => {
                let target = tab_ref.active_diff_target()?;
                match target {
                    ActiveDiff::Comparison { comparison, path } => self
                        .file_tree_diff
                        .comparison_diff_states
                        .peek(&(id, worktree, path, comparison))
                        .cloned(),
                    _ => self
                        .file_tree_diff
                        .diff_states
                        .peek(&(id, worktree, target))
                        .cloned(),
                }
            }
            CenterView::FilePreview | CenterView::Graph => None,
        }
    }

    pub(crate) fn active_diff_state(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<Entity<DiffState>> {
        let tab = self.active_tab()?;
        match tab.read(cx).center_view() {
            CenterView::Diff => {
                let target = tab.read(cx).active_diff_target()?;
                match target {
                    ActiveDiff::Comparison { comparison, path } => {
                        Some(self.comparison_diff_state(&tab, comparison, &path, cx))
                    }
                    _ => Some(self.diff_state(&tab, cx)),
                }
            }
            CenterView::FilePreview | CenterView::Graph => None,
        }
    }

    pub(crate) fn is_showing_text_diff(&self, cx: &App) -> bool {
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let tab = tab.read(cx);
        match tab.center_view() {
            CenterView::Diff => {
                let diff = match tab.active_diff_target() {
                    Some(ActiveDiff::Comparison { .. }) => tab.comparison_diff(),
                    _ => tab.diff(),
                };
                let Some(diff) = diff else {
                    return false;
                };
                let has_markdown =
                    diff.markdown_preview.is_some() || diff.markdown_before.is_some();
                let has_image = diff.image.is_some();
                diff.submodule.is_none()
                    && !(has_markdown && self.file_tree_diff.diff_markdown_preview)
                    && !has_image
            }
            CenterView::FilePreview => {
                tab.file_preview()
                    .is_some_and(|preview| match &preview.content {
                        githunk_git_core::RepoFilePreviewContent::Text { is_markdown, .. } => {
                            !(*is_markdown && self.file_tree_diff.diff_markdown_preview)
                        }
                        _ => false,
                    })
            }
            CenterView::Graph => false,
        }
    }

    pub(crate) fn active_diff_patch(&self, cx: &App) -> Option<Arc<String>> {
        let tab = self.active_tab()?;
        let tab = tab.read(cx);
        if tab.center_view() != CenterView::Diff {
            return None;
        }
        let diff = match tab.active_diff_target() {
            Some(ActiveDiff::Comparison { .. }) => tab.comparison_diff(),
            _ => tab.diff(),
        }?;
        if !diff.full_patch.is_empty() {
            Some(Arc::clone(&diff.full_patch))
        } else {
            Some(Arc::clone(&diff.patch))
        }
    }

    pub(crate) fn record_diff_text_hover(
        &mut self,
        pos: &gpui_kit::component::diff::DiffTextPosition,
    ) {
        self.file_tree_diff.hovered_code_line = Some(pos.position().clone());
        if self.file_tree_diff.code_text_dragging {
            self.file_tree_diff.code_text_drag_focus = Some(pos.position().clone());
        }
        self.search_inputs
            .diff_search
            .record_pointer_position(pos.position().clone(), pos.offset());
    }

    pub(crate) fn reset_code_pointer_state(&mut self) {
        self.file_tree_diff.hovered_code_line = None;
        self.file_tree_diff.code_text_dragging = false;
        self.file_tree_diff.code_text_drag_anchor = None;
        self.file_tree_diff.code_text_drag_focus = None;
        self.file_tree_diff.diff_line_drag_active = false;
    }

    pub(crate) fn record_diff_line_hover(&mut self, pos: Option<&DiffLinePosition>) {
        let Some(pos) = pos else {
            return;
        };
        self.file_tree_diff.hovered_code_line = Some(pos.clone());
        if self.file_tree_diff.code_text_dragging {
            self.file_tree_diff.code_text_drag_focus = Some(pos.clone());
        }
    }

    pub(crate) fn clear_hovered_code_line(&mut self) {
        self.file_tree_diff.hovered_code_line = None;
    }

    pub(crate) fn begin_code_text_drag(&mut self, shift: bool) {
        if self.file_tree_diff.diff_line_drag_active {
            return;
        }
        self.file_tree_diff.code_text_dragging = true;
        let current = self.file_tree_diff.hovered_code_line.clone().or_else(|| {
            self.search_inputs
                .diff_search
                .last_pointer_pos
                .as_ref()
                .map(|(pos, _)| pos.clone())
        });
        if !shift || self.file_tree_diff.code_text_drag_anchor.is_none() {
            self.file_tree_diff.code_text_drag_anchor = current.clone();
        }
        self.file_tree_diff.code_text_drag_focus = current;
    }

    pub(crate) fn end_code_text_drag(
        &mut self,
        released_inside: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::take(&mut self.file_tree_diff.code_text_dragging) {
            if let Some(range) = self.active_code_selection_range(cx) {
                let pos =
                    DiffLinePosition::new(range.path().clone(), range.end_side(), range.end());
                self.set_code_cursor(pos, cx);
                if let Some(state) = self.active_diff_state(cx) {
                    state.read(cx).focus_handle(cx).focus(window, cx);
                }
            } else if released_inside
                && !self.file_tree_diff.diff_blame_enabled
                && !self.is_showing_structured_conflict(cx)
                && let Some(pos) = self.file_tree_diff.hovered_code_line.clone()
                && Some(pos.path().as_str()) == self.active_code_file_path(cx).as_deref()
            {
                self.record_diff_line_click(&pos, window, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn active_code_selection_range(&self, cx: &App) -> Option<DiffLineRange> {
        let active_path = self.active_code_file_path(cx)?;
        if self.file_tree_diff.diff_blame_enabled {
            return None;
        }
        let diff_state = self.peek_active_diff_state(cx)?;
        let state = diff_state.read(cx);
        let selected_lines = state.selected_lines();
        let selected_text = state.selected_text(cx);
        let files = state.files();
        let drag_endpoints = self
            .file_tree_diff
            .code_text_drag_anchor
            .as_ref()
            .zip(self.file_tree_diff.code_text_drag_focus.as_ref())
            .filter(|(a, b)| a.path().as_str() == active_path && b.path().as_str() == active_path);
        type DiffSideLinesSlice<'a> = (
            &'a [(DiffLinePosition, String)],
            &'a [(DiffLinePosition, String)],
        );
        let (orig_owned, mod_owned);
        let (original_lines, modified_lines): DiffSideLinesSlice<'_> =
            if side_lines_match_path(&self.search_inputs.diff_search.side_lines, &active_path) {
                (
                    &self.search_inputs.diff_search.side_lines.original,
                    &self.search_inputs.diff_search.side_lines.modified,
                )
            } else {
                let collected = collect_side_lines_for_path(
                    &active_path,
                    self.active_diff_patch(cx).as_deref().map(String::as_str),
                    files,
                );
                orig_owned = collected.original;
                mod_owned = collected.modified;
                (&orig_owned, &mod_owned)
            };
        let preferred_side = self
            .search_inputs
            .diff_search
            .last_pointer_pos
            .as_ref()
            .filter(|(pos, _)| pos.path().as_str() == active_path)
            .map(|(pos, _)| pos.side())
            .unwrap_or(self.search_inputs.diff_search.active_side);
        let cursor_hint = self
            .active_code_cursor(cx)
            .filter(|c| c.path().as_str() == active_path);
        resolve_code_selection_range(
            &active_path,
            selected_lines,
            &selected_text,
            drag_endpoints,
            original_lines,
            modified_lines,
            preferred_side,
            cursor_hint.as_ref(),
            files,
        )
    }

    pub(crate) fn active_code_file_path(&self, cx: &App) -> Option<String> {
        let tab = self.active_tab()?.read(cx);
        match tab.center_view() {
            CenterView::FilePreview => tab.file_preview_path().map(|p| p.display().to_string()),
            CenterView::Diff => tab
                .active_diff_target()
                .map(|target| target.path().display().to_string()),
            CenterView::Graph => None,
        }
    }

    pub(crate) fn active_code_cursor(&self, cx: &App) -> Option<DiffLinePosition> {
        let tab = self.active_tab()?.read(cx);
        let path = self.active_code_file_path(cx)?;
        if self.is_showing_file_preview_editor(cx)
            && let Some(editor) = self.file_tree_diff.file_preview_editor.as_ref()
        {
            let line = editor.read(cx).cursor_position().line as usize + 1;
            return Some(DiffLinePosition::new(path, DiffSide::Modified, line));
        }
        self.file_tree_diff
            .code_cursors
            .peek(&(tab.id, tab.active_worktree.clone(), path))
            .cloned()
    }

    pub(crate) fn set_code_cursor(&mut self, pos: DiffLinePosition, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (id, worktree) = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone())
        };
        let key = (id, worktree, pos.path().to_string());
        if self.file_tree_diff.code_cursors.peek(&key) == Some(&pos) {
            return;
        }
        self.file_tree_diff.code_cursors.put(key, pos);
        cx.notify();
    }

    pub(crate) fn handle_diff_event(
        &mut self,
        state: &Entity<DiffState>,
        event: &DiffEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            DiffEvent::SelectionStarted(_) => {
                self.file_tree_diff.diff_line_drag_active = true;
                self.file_tree_diff.code_text_dragging = false;
                self.file_tree_diff.code_text_drag_anchor = None;
                self.file_tree_diff.code_text_drag_focus = None;
            }
            DiffEvent::SelectionChanged(Some(range)) => {
                let pos =
                    DiffLinePosition::new(range.path().clone(), range.end_side(), range.end());
                self.set_code_cursor(pos, cx);
            }
            DiffEvent::SelectionEnded(range) => {
                let pos =
                    DiffLinePosition::new(range.path().clone(), range.end_side(), range.end());
                self.set_code_cursor(pos, cx);
                self.file_tree_diff.diff_line_drag_active = false;
            }
            DiffEvent::Scrolled
                if self
                    .peek_active_diff_state(cx)
                    .is_some_and(|active| active == *state) =>
            {
                let side = self.search_inputs.diff_search.active_side;
                let diff = state.read(cx);
                let top = diff.top_visible_line(side).or_else(|| {
                    let fallback = match side {
                        DiffSide::Original => DiffSide::Modified,
                        DiffSide::Modified => DiffSide::Original,
                    };
                    diff.top_visible_line(fallback)
                });
                if let Some(pos) = top {
                    self.search_inputs
                        .diff_search
                        .record_viewport_top_line(pos.line());
                }
            }
            _ => {}
        }
    }

    pub(crate) fn step_code_cursor(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.review.active_popover.is_some() {
            return false;
        }
        if self.file_tree_diff.diff_blame_enabled
            && self.file_tree_diff.blame_focus_handle.is_focused(window)
        {
            let Some(key) = self.active_blame_key(cx) else {
                return false;
            };
            let Some(BlameCacheEntry::Loaded(file_blame)) =
                self.file_tree_diff.blame_cache.peek(&key).cloned()
            else {
                return false;
            };
            let line_count = file_blame.lines.len();
            if line_count == 0 {
                return false;
            }
            let Some(path) = self.active_code_file_path(cx) else {
                return false;
            };
            let current_line = self
                .active_code_cursor(cx)
                .filter(|pos| pos.path().as_str() == path)
                .or_else(|| self.file_tree_diff.blame_expanded_line.clone())
                .map(|pos| pos.line());
            let next_line = match current_line {
                Some(line) => {
                    let ix = line.saturating_sub(1).min(line_count - 1);
                    ix.saturating_add_signed(delta).min(line_count - 1) + 1
                }
                None if delta >= 0 => 1,
                None => line_count,
            };
            let next_pos = DiffLinePosition::new(path, DiffSide::Modified, next_line);
            self.set_code_cursor(next_pos.clone(), cx);
            self.file_tree_diff.blame_expanded_line = Some(next_pos);
            self.file_tree_diff
                .blame_scroll
                .scroll_to_item(next_line - 1, ScrollStrategy::Nearest);
            cx.notify();
            return true;
        }

        if self.is_showing_structured_conflict(cx)
            && self.file_tree_diff.conflict_focus_handle.is_focused(window)
        {
            if let Some(editor) = self.file_tree_diff.conflict_result_textarea.as_ref()
                && editor.read(cx).focus_handle(cx).is_focused(window)
            {
                return false;
            }
            let Some(path) = self.active_conflict_path(cx) else {
                return false;
            };
            let Some(model) = self.file_tree_diff.conflict_model.as_ref() else {
                return false;
            };
            let current = self
                .active_code_cursor(cx)
                .filter(|pos| pos.path().as_str() == path);
            let side = match current.as_ref().map(DiffLinePosition::side) {
                Some(DiffSide::Original) | None => ui::ConflictSide::Current,
                Some(DiffSide::Modified) => ui::ConflictSide::Incoming,
            };
            let lines =
                ui::conflict_side_line_numbers(model, side, self.file_tree_diff.conflict_show_base);
            let Some(next_line) = step_sorted_line_numbers(
                &lines,
                current.as_ref().map(DiffLinePosition::line),
                delta,
            ) else {
                return false;
            };
            let target_row = ui::conflict_row_index_for_line(
                model,
                side,
                self.file_tree_diff.conflict_show_base,
                next_line,
            );
            let diff_side = match side {
                ui::ConflictSide::Current => DiffSide::Original,
                ui::ConflictSide::Incoming => DiffSide::Modified,
            };
            let next_pos = DiffLinePosition::new(path, diff_side, next_line);
            self.set_code_cursor(next_pos, cx);
            if let Some(row) = target_row {
                let scroll = match side {
                    ui::ConflictSide::Current => {
                        &self.file_tree_diff.conflict_current_scroll.vertical
                    }
                    ui::ConflictSide::Incoming => {
                        &self.file_tree_diff.conflict_incoming_scroll.vertical
                    }
                };
                scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            }
            cx.notify();
            return true;
        }

        let Some(diff_state) = self.active_diff_state(cx) else {
            return false;
        };
        if !diff_state.read(cx).focus_handle(cx).is_focused(window) {
            return false;
        }
        let current = self.active_code_cursor(cx);
        let patch = self.active_diff_patch(cx);
        let next_pos = {
            let state = diff_state.read(cx);
            next_diff_cursor_position(
                state,
                current.as_ref(),
                patch.as_deref().map(String::as_str),
                delta,
            )
        };
        let Some(next_pos) = next_pos else {
            return false;
        };
        self.set_code_cursor(next_pos.clone(), cx);
        diff_state.update(cx, |state, cx| {
            state.set_selected_lines(None, cx);
            state.scroll_to_line(next_pos, cx);
        });
        cx.notify();
        true
    }

    pub(crate) fn record_diff_line_click(
        &mut self,
        pos: &DiffLinePosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_code_cursor(pos.clone(), cx);
        let mode = self
            .active_diff_state(cx)
            .map(|s| {
                if !self.file_tree_diff.diff_blame_enabled {
                    s.update(cx, |state, cx| state.set_selected_lines(None, cx));
                    s.read(cx).focus_handle(cx).focus(window, cx);
                }
                s.read(cx).mode()
            })
            .unwrap_or(self.file_tree_diff.diff_mode);
        self.search_inputs
            .diff_search
            .record_clicked_position(pos.clone(), mode);
        if self.file_tree_diff.diff_blame_enabled {
            self.toggle_blame_line(pos.clone(), window, cx);
        }
    }

    pub(crate) fn focused_diff_search_side(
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

    pub(crate) fn open_diff_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(crate) fn toggle_diff_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(crate) fn close_diff_search_side(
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

    pub(crate) fn close_focused_diff_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(side) = self.focused_diff_search_side(window, cx) {
            self.close_diff_search_side(side, window, cx);
        } else {
            self.close_all_diff_searches(window, cx);
        }
    }

    pub(crate) fn close_all_diff_searches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search_inputs.diff_search.is_any_open() {
            return;
        }
        self.search_inputs.diff_search.left.open = false;
        self.search_inputs.diff_search.right.open = false;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn set_diff_search_query(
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
        if cfg!(test) || query.is_empty() {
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

    pub(crate) fn toggle_diff_search_case(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        cx: &mut Context<Self>,
    ) {
        let opts = &mut self.search_inputs.diff_search.side_state_mut(side).options;
        opts.case_sensitive = !opts.case_sensitive;
        self.recompute_and_scroll_diff_search(side, cx);
    }

    pub(crate) fn toggle_diff_search_word(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        cx: &mut Context<Self>,
    ) {
        let opts = &mut self.search_inputs.diff_search.side_state_mut(side).options;
        opts.whole_word = !opts.whole_word;
        self.recompute_and_scroll_diff_search(side, cx);
    }

    pub(crate) fn toggle_diff_search_regex(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        cx: &mut Context<Self>,
    ) {
        let opts = &mut self.search_inputs.diff_search.side_state_mut(side).options;
        opts.regex = !opts.regex;
        self.recompute_and_scroll_diff_search(side, cx);
    }

    fn recompute_and_scroll_diff_search(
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

    pub(crate) fn step_diff_search_side(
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

    pub(crate) fn step_focused_diff_search(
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

    pub(crate) fn diff_select_next_occurrence(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn clear_diff_multi_selection(&mut self, cx: &mut Context<Self>) {
        if self.search_inputs.diff_search.clear_multi_selection() {
            cx.notify();
        }
    }
}

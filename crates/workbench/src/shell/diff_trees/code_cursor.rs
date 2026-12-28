use super::*;

impl AppShell {
    pub fn peek_active_diff_state(&self, cx: &App) -> Option<Entity<DiffState>> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let id = tab_ref.id;
        let worktree = tab_ref.active_worktree.clone();
        match tab_ref.center_view() {
            CenterView::Diff => {
                if let Some((multi_state, _)) = self.peek_active_multi_file_diff(cx) {
                    return Some(multi_state);
                }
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
            CenterView::FilePreview | CenterView::Graph | CenterView::PluginView => None,
        }
    }

    pub fn active_diff_state(&mut self, cx: &mut Context<Self>) -> Option<Entity<DiffState>> {
        let tab = self.active_tab()?;
        match tab.read(cx).center_view() {
            CenterView::Diff => {
                if let Some((multi_state, _)) = self.peek_active_multi_file_diff(cx) {
                    return Some(multi_state);
                }
                let target = tab.read(cx).active_diff_target()?;
                match target {
                    ActiveDiff::Comparison { comparison, path } => {
                        Some(self.comparison_diff_state(&tab, comparison, &path, cx))
                    }
                    _ => Some(self.diff_state(&tab, cx)),
                }
            }
            CenterView::FilePreview | CenterView::Graph | CenterView::PluginView => None,
        }
    }

    pub fn is_showing_text_diff(&self, cx: &App) -> bool {
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let tab = tab.read(cx);
        match tab.center_view() {
            CenterView::Diff => {
                if let Some((multi_state, _)) = self.peek_active_multi_file_diff(cx) {
                    return !multi_state.read(cx).files().is_empty();
                }
                if self.is_showing_structured_conflict(cx) {
                    return true;
                }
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
                        githunk_core::RepoFilePreviewContent::Text { is_markdown, .. } => {
                            !(*is_markdown && self.file_tree_diff.diff_markdown_preview)
                        }
                        _ => false,
                    })
            }
            CenterView::Graph | CenterView::PluginView => false,
        }
    }

    pub fn active_diff_patch(&self, cx: &App) -> Option<Arc<String>> {
        let tab = self.active_tab()?;
        let tab = tab.read(cx);
        if tab.center_view() != CenterView::Diff {
            return None;
        }
        if let Some((_, multi_diff)) = self.peek_active_multi_file_diff(cx) {
            return multi_diff.map(|diff| {
                if !diff.full_patch.is_empty() {
                    Arc::clone(&diff.full_patch)
                } else {
                    Arc::clone(&diff.patch)
                }
            });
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

    pub fn record_diff_text_hover(&mut self, pos: &githunk_diff::DiffTextPosition) {
        self.file_tree_diff.hovered_code_line = Some(pos.position().clone());
        if self.file_tree_diff.code_text_dragging {
            self.file_tree_diff.code_text_drag_focus = Some(pos.position().clone());
        }
        self.search_inputs
            .diff_search
            .record_pointer_position(pos.position().clone(), pos.offset());
    }

    pub fn reset_code_pointer_state(&mut self) {
        self.file_tree_diff.hovered_code_line = None;
        self.file_tree_diff.code_text_dragging = false;
        self.file_tree_diff.code_text_drag_anchor = None;
        self.file_tree_diff.code_text_drag_focus = None;
        self.file_tree_diff.diff_line_drag_active = false;
    }

    pub fn record_diff_line_hover(&mut self, pos: Option<&DiffLinePosition>) {
        let Some(pos) = pos else {
            return;
        };
        self.file_tree_diff.hovered_code_line = Some(pos.clone());
        if self.file_tree_diff.code_text_dragging {
            self.file_tree_diff.code_text_drag_focus = Some(pos.clone());
        }
    }

    pub fn clear_hovered_code_line(&mut self) {
        self.file_tree_diff.hovered_code_line = None;
    }

    pub fn begin_code_text_drag(&mut self, shift: bool) {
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

    pub fn end_code_text_drag(
        &mut self,
        released_inside: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::take(&mut self.file_tree_diff.code_text_dragging) {
            if let Some(range) = self.active_code_selection_range(cx) {
                let pos = DiffLinePosition::new(range.path(), range.end_side(), range.end());
                self.set_code_cursor(pos, cx);
                if let Some(state) = self.active_diff_state(cx) {
                    let handle = state.read(cx).focus_handle().clone();
                    handle.focus(window, cx);
                }
            } else if released_inside
                && !self.file_tree_diff.diff_blame_enabled
                && !self.is_showing_structured_conflict(cx)
                && let Some(pos) = self.file_tree_diff.hovered_code_line.clone()
                && Some(pos.path()) == self.active_code_file_path(cx).as_deref()
            {
                self.record_diff_line_click(&pos, window, cx);
            }
            cx.notify();
        }
    }

    pub fn active_code_selection_range(&self, cx: &App) -> Option<DiffLineRange> {
        self.active_code_selection_range_with_selected(None, cx)
    }

    pub fn active_code_selection_range_with_selected(
        &self,
        precomputed_selected: Option<&str>,
        cx: &App,
    ) -> Option<DiffLineRange> {
        let active_path = self.active_code_file_path(cx)?;
        if self.file_tree_diff.diff_blame_enabled {
            return None;
        }
        let diff_state = self.peek_active_diff_state(cx)?;
        let state = diff_state.read(cx);
        let selected_lines = state.selected_lines();
        let files = state.files();
        if let Some(range) = selected_lines.as_ref()
            && range.path() == active_path
        {
            let (side, lo, hi) = normalize_diff_line_range(range, files);
            return Some(DiffLineRange::new(active_path, side, lo, hi));
        }
        let selected_text_owned;
        let selected_text: &str = match precomputed_selected {
            Some(text) => text,
            None => {
                selected_text_owned = state.selected_text();
                &selected_text_owned
            }
        };
        let drag_endpoints = self
            .file_tree_diff
            .code_text_drag_anchor
            .as_ref()
            .zip(self.file_tree_diff.code_text_drag_focus.as_ref())
            .filter(|(a, b)| a.path() == active_path && b.path() == active_path);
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
            .filter(|(pos, _)| pos.path() == active_path)
            .map(|(pos, _)| pos.side())
            .unwrap_or(self.search_inputs.diff_search.active_side);
        let cursor_hint = self
            .active_code_cursor(cx)
            .filter(|c| c.path() == active_path);
        resolve_code_selection_range(
            &active_path,
            selected_lines,
            selected_text,
            drag_endpoints,
            original_lines,
            modified_lines,
            preferred_side,
            cursor_hint.as_ref(),
            files,
        )
    }

    pub fn active_code_file_path(&self, cx: &App) -> Option<String> {
        let tab = self.active_tab()?.read(cx);
        match tab.center_view() {
            CenterView::FilePreview => tab.file_preview_path().map(|p| p.display().to_string()),
            CenterView::Diff => tab
                .active_diff_target()
                .map(|target| target.path().display().to_string()),
            CenterView::Graph | CenterView::PluginView => None,
        }
    }

    pub fn active_code_cursor(&self, cx: &App) -> Option<DiffLinePosition> {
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

    pub fn set_code_cursor(&mut self, pos: DiffLinePosition, cx: &mut Context<Self>) {
        const INLINE_BLAME_REVEAL_DELAY: Duration = Duration::from_millis(300);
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
        self.file_tree_diff.code_cursors.put(key, pos.clone());
        self.file_tree_diff.inline_blame_revealed_pos = None;
        self.file_tree_diff.inline_blame_delay_gen =
            self.file_tree_diff.inline_blame_delay_gen.wrapping_add(1);
        let delay_gen = self.file_tree_diff.inline_blame_delay_gen;
        let target_pos = pos;
        let app = cx.weak_entity();
        self.file_tree_diff.inline_blame_delay_task = Some(cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(INLINE_BLAME_REVEAL_DELAY)
                .await;
            let _ = app.update(cx, |app, cx| {
                if app.file_tree_diff.inline_blame_delay_gen != delay_gen {
                    return;
                }
                let matches_single = app.active_code_cursor(cx).as_ref() == Some(&target_pos);
                let matches_multi = app
                    .peek_active_multi_file_diff(cx)
                    .is_some_and(|(ms, _)| ms.read(cx).cursor() == Some(&target_pos));
                if !matches_single && !matches_multi {
                    return;
                }
                app.file_tree_diff.inline_blame_revealed_pos = Some(target_pos);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn handle_diff_event(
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
                let pos = DiffLinePosition::new(range.path(), range.end_side(), range.end());
                self.set_code_cursor(pos, cx);
            }
            DiffEvent::SelectionEnded(range) => {
                let pos = DiffLinePosition::new(range.path(), range.end_side(), range.end());
                self.set_code_cursor(pos, cx);
                self.file_tree_diff.diff_line_drag_active = false;
            }
            DiffEvent::Scrolled
                if self
                    .peek_active_diff_state(cx)
                    .is_some_and(|active| active == *state) =>
            {
                if self.file_tree_diff.diff_multi_file {
                    self.file_tree_diff.multi_file_pending_scroll = None;
                }
                let search_open = self.search_inputs.diff_search.left.open
                    || self.search_inputs.diff_search.right.open;
                let sticky_path = if self.file_tree_diff.diff_multi_file {
                    state.read(cx).sticky_file().map(|(_, p)| p)
                } else {
                    None
                };
                let top = if search_open
                    || (self.file_tree_diff.diff_multi_file && sticky_path.is_none())
                {
                    let side = self.search_inputs.diff_search.active_side;
                    let diff = state.read(cx);
                    diff.top_visible_line(side).or_else(|| {
                        let fallback = match side {
                            DiffSide::Original => DiffSide::Modified,
                            DiffSide::Modified => DiffSide::Original,
                        };
                        diff.top_visible_line(fallback)
                    })
                } else {
                    None
                };
                if let Some(pos) = top.as_ref() {
                    self.search_inputs
                        .diff_search
                        .record_viewport_top_line(pos.line());
                }
                let sticky_or_top_path = if self.file_tree_diff.diff_multi_file {
                    sticky_path.or_else(|| top.map(|p| p.path().to_owned()))
                } else {
                    None
                };
                if let Some(path) = sticky_or_top_path {
                    self.schedule_inspector_selection_sync_from_multi_file(path, cx);
                }
            }
            _ => {}
        }
    }

    pub fn step_code_cursor(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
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
                .filter(|pos| pos.path() == path)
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
            let current = self.active_code_cursor(cx).filter(|pos| pos.path() == path);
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
        if !diff_state.read(cx).focus_handle().is_focused(window) {
            return false;
        }
        if let Some(current) = self.active_code_cursor(cx) {
            diff_state.update(cx, |state, _| {
                if state.cursor() != Some(&current) {
                    state.set_cursor_silent(current);
                }
            });
        }
        let Some(next_pos) = diff_state.update(cx, |state, cx| state.step_cursor(delta, cx)) else {
            return false;
        };
        self.set_code_cursor(next_pos, cx);
        cx.notify();
        true
    }

    pub fn record_diff_line_click(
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
                    let handle = s.read(cx).focus_handle().clone();
                    handle.focus(window, cx);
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
}

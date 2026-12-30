use super::*;

impl NativeDiffState {
    pub fn expand_unchanged(&mut self, cx: &mut Context<Self>) {
        if self.all_unchanged_expanded
            && self.full_context
            && self.document.files().iter().all(|f| {
                f.full_new_lines.is_none()
                    || (0..f.hunks.len().saturating_add(1)).all(|gap_ix| {
                        f.gap_bounds(gap_ix).is_none()
                            || f.expanded_gaps
                                .get(&gap_ix)
                                .is_some_and(|g| g.fully_expanded)
                    })
            })
        {
            return;
        }
        self.all_unchanged_expanded = true;
        self.full_context = true;
        for file in self.document.files_mut() {
            file.expand_all_context();
        }
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn collapse_unchanged(&mut self, cx: &mut Context<Self>) {
        let want_full = self.context_lines.is_none();
        let has_expanded = self
            .document
            .files()
            .iter()
            .any(|f| !f.expanded_gaps.is_empty() || !f.expanded_hunk_folds.is_empty());
        if !self.all_unchanged_expanded && self.full_context == want_full && !has_expanded {
            return;
        }
        self.all_unchanged_expanded = false;
        self.full_context = want_full;
        for file in self.document.files_mut() {
            file.collapse_all_context();
        }
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn set_syntax_highlighter<F>(&mut self, highlighter: F, cx: &mut Context<Self>)
    where
        F: Fn(&str, &str) -> Vec<(Range<usize>, HighlightStyle)> + 'static,
    {
        self.custom_highlighter = Some(Rc::new(highlighter));
        self.custom_highlighter_key = None;
        self.custom_hl_cache.borrow_mut().clear();
        self.doc_revision = self.doc_revision.wrapping_add(1);
        cx.notify();
    }

    /// Sets a custom syntax highlighter only when `key` (e.g. active theme
    /// pointer) changed, avoiding redundant cache clears and repaints on
    /// background diff refreshes.
    pub fn set_syntax_highlighter_with_key<F>(
        &mut self,
        key: usize,
        highlighter: F,
        cx: &mut Context<Self>,
    ) where
        F: Fn(&str, &str) -> Vec<(Range<usize>, HighlightStyle)> + 'static,
    {
        if self.custom_highlighter.is_some() && self.custom_highlighter_key == Some(key) {
            return;
        }
        self.custom_highlighter = Some(Rc::new(highlighter));
        self.custom_highlighter_key = Some(key);
        self.custom_hl_cache.borrow_mut().clear();
        self.doc_revision = self.doc_revision.wrapping_add(1);
        cx.notify();
    }

    pub fn clear_syntax_highlighter(&mut self, cx: &mut Context<Self>) {
        self.custom_highlighter_key = None;
        if self.custom_highlighter.take().is_some() {
            self.custom_hl_cache.borrow_mut().clear();
            self.doc_revision = self.doc_revision.wrapping_add(1);
            cx.notify();
        }
    }

    pub fn toggle_file_viewed(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let next_viewed = self.document.file(path).is_some_and(|f| !f.viewed);
        if !self.document.set_file_viewed(path, next_viewed) {
            return false;
        }
        let scrolled_in_file = next_viewed && self.is_scrolled_inside_file(path);
        self.reproject_with_dirty(false, Some(&[path]));
        if scrolled_in_file {
            self.scroll_to_file_header_top(path);
        }
        cx.emit(NativeDiffEvent::FileViewedToggled {
            path: path.to_owned(),
            viewed: next_viewed,
        });
        cx.notify();
        true
    }

    fn is_scrolled_inside_file(&self, path: &str) -> bool {
        let top = self.list_state.logical_scroll_top().item_ix;
        self.projected
            .rows
            .get(top)
            .and_then(|r| self.document.files().get(r.file_ix))
            .is_some_and(|f| f.path == path)
    }

    fn scroll_to_file_header_top(&self, path: &str) {
        if let Some((hdr_ix, _)) = self
            .projected
            .file_header_rows
            .iter()
            .find(|(_, p)| p == path)
        {
            self.list_state.scroll_to(ListOffset {
                item_ix: *hdr_ix,
                offset_in_item: px(0.0),
            });
        }
    }

    pub fn toggle_file_collapsed(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let will_collapse = self.document.file(path).is_some_and(|f| !f.collapsed);
        let scrolled_in_file = will_collapse && self.is_scrolled_inside_file(path);
        if !self.document.toggle_file_collapsed(path) {
            return false;
        }
        self.reproject_with_dirty(false, Some(&[path]));
        if scrolled_in_file {
            self.scroll_to_file_header_top(path);
        }
        cx.notify();
        true
    }

    pub fn set_file_collapsed(
        &mut self,
        path: &str,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(file) = self
            .document
            .files_mut()
            .iter_mut()
            .find(|f| f.path == path)
        else {
            return false;
        };
        if file.collapsed == collapsed {
            return false;
        }
        let scrolled_in_file = collapsed && self.is_scrolled_inside_file(path);
        if let Some(f) = self
            .document
            .files_mut()
            .iter_mut()
            .find(|f| f.path == path)
        {
            f.collapsed = collapsed;
        }
        self.reproject_with_dirty(false, Some(&[path]));
        if scrolled_in_file {
            self.scroll_to_file_header_top(path);
        }
        cx.notify();
        true
    }

    pub fn set_all_files_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        let mut changed = false;
        for file in self.document.files_mut() {
            if file.collapsed != collapsed {
                file.collapsed = collapsed;
                changed = true;
            }
        }
        if changed {
            self.reproject_preserving_scroll(false);
            cx.notify();
        }
    }

    pub fn is_file_collapsed(&self, path: &str) -> bool {
        self.document.file(path).is_some_and(|f| f.collapsed)
    }

    pub fn expand_context(
        &mut self,
        file_ix: usize,
        gap_ix: usize,
        direction: ExpandDirection,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(path) = self.document.files().get(file_ix).map(|f| f.path.clone()) else {
            return false;
        };
        if self.document.expand_context_gap(file_ix, gap_ix, direction) {
            self.reproject_with_dirty(false, Some(&[path.as_str()]));
            cx.emit(NativeDiffEvent::ExpandContext {
                path,
                gap_ix,
                direction,
            });
            cx.notify();
            return true;
        }
        cx.emit(NativeDiffEvent::ExpandContext {
            path,
            gap_ix,
            direction,
        });
        false
    }

    pub fn expand_in_hunk_fold(
        &mut self,
        file_ix: usize,
        hunk_ix: usize,
        fold_start: usize,
        total_foldable: usize,
        direction: ExpandDirection,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(path) = self.document.files().get(file_ix).map(|f| f.path.clone()) else {
            return false;
        };
        if self.document.expand_in_hunk_fold(
            file_ix,
            hunk_ix,
            fold_start,
            total_foldable,
            direction,
        ) {
            self.reproject_with_dirty(false, Some(&[path.as_str()]));
            cx.notify();
            return true;
        }
        false
    }

    pub fn inject_expanded_gap(
        &mut self,
        file_ix: usize,
        gap_ix: usize,
        lines: Vec<DiffSourceLine>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(path) = self.document.files().get(file_ix).map(|f| f.path.clone()) else {
            return false;
        };
        if !self.document.inject_expanded_gap(file_ix, gap_ix, lines) {
            return false;
        }
        self.reproject_with_dirty(false, Some(&[path.as_str()]));
        cx.notify();
        true
    }
}

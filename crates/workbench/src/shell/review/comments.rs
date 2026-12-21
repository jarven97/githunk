use super::*;

impl AppShell {
    pub fn sync_pending_review_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.review.active_popover.is_some() || self.review.pending.is_some() {
            self.ensure_review_inputs(window, cx);
            if std::mem::take(&mut self.review.pending_clear_comment_input)
                && let Some(input) = self.review.comment_input.clone()
            {
                input.update(cx, |input, cx| input.set_value("", window, cx));
                input.read(cx).focus_handle(cx).focus(window, cx);
            }
            if let Some(text) = self.review.pending_set_comment_input.take()
                && let Some(input) = self.review.comment_input.clone()
            {
                input.update(cx, |input, cx| input.set_value(text, window, cx));
                input.read(cx).focus_handle(cx).focus(window, cx);
            }
        } else {
            self.review.pending_clear_comment_input = false;
            self.review.pending_set_comment_input = None;
        }

        if let Some(jump) = self.review.pending_jump_popover.clone()
            && self.active_code_file_path(cx).as_deref() == Some(jump.anchor.path().as_str())
        {
            if self.file_tree_diff.diff_blame_enabled {
                if let Some(key) = self.active_blame_key(cx)
                    && let Some(super::super::BlameCacheEntry::Loaded(file_blame)) =
                        self.file_tree_diff.blame_cache.peek(&key).cloned()
                    && !file_blame.is_empty()
                {
                    let line_ix = jump
                        .anchor
                        .line()
                        .saturating_sub(1)
                        .min(file_blame.lines.len() - 1);
                    self.file_tree_diff
                        .blame_scroll
                        .scroll_to_item(line_ix, gpui_kit::ScrollStrategy::Center);
                    self.set_code_cursor(jump.anchor.clone(), cx);
                    self.review.active_popover = Some(jump);
                    self.review.pending_jump_popover = None;
                }
            } else if let Some(diff_state) = self.peek_active_diff_state(cx)
                && diff_state.read(cx).has_line(&jump.anchor)
            {
                let anchor = jump.anchor.clone();
                diff_state.update(cx, |state, cx| state.scroll_to_line(anchor, cx));
                self.set_code_cursor(jump.anchor.clone(), cx);
                self.review.active_popover = Some(jump);
                self.review.pending_jump_popover = None;
            }
        }
    }

    pub fn open_review_popover(
        &mut self,
        anchor: DiffLinePosition,
        mode: ReviewPopoverMode,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if mode == ReviewPopoverMode::View {
            self.review.pending = None;
            self.review.editing_comment_id = None;
        }
        self.review.active_popover = Some(ActiveReviewPopover { anchor, mode });
        cx.notify();
    }

    pub fn close_review_popover(&mut self, cx: &mut Context<Self>) {
        self.review.active_popover = None;
        self.review.pending = None;
        self.review.pending_extra_snippets.clear();
        self.review.appending_snippet_target = None;
        self.review.editing_comment_id = None;
        self.review.pending_clear_comment_input = false;
        self.review.pending_set_comment_input = None;
        self.review.pending_jump_popover = None;
        if let Some(diff_state) = self.peek_active_diff_state(cx) {
            diff_state.update(cx, |state, cx| state.set_selected_lines(None, cx));
        }
        cx.notify();
    }

    pub fn toggle_review_gutter_popover(
        &mut self,
        pos: DiffLinePosition,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open {
            self.set_code_cursor(pos.clone(), cx);
            if let Some(comment_id) = self.first_review_comment_covering(&pos, cx) {
                self.begin_edit_review_comment_at(comment_id, Some(pos), window, cx);
            } else {
                self.open_review_popover(pos, ReviewPopoverMode::View, window, cx);
            }
        } else if self
            .review
            .active_popover
            .as_ref()
            .is_some_and(|active| active.anchor == pos)
        {
            self.close_review_popover(cx);
        }
    }

    fn first_review_comment_covering(&self, pos: &DiffLinePosition, cx: &App) -> Option<String> {
        let context = self.review_context(cx)?;
        let draft = self.review.drafts.get(&context.key)?;
        let target_side = match pos.side() {
            DiffSide::Original => "original",
            DiffSide::Modified => "modified",
        };
        let line = pos.line() as u32;
        // Prefer a comment whose snippet starts on this exact line, otherwise any comment covering it.
        let path = pos.path().as_str();
        let exact = draft.comments.iter().find(|c| {
            c.all_snippets().iter().any(|s| {
                let side = match s.side.as_deref() {
                    Some("original") => "original",
                    _ => "modified",
                };
                s.path == path
                    && side == target_side
                    && s.start_line.is_some_and(|st| st.max(1) == line)
            })
        });
        exact
            .or_else(|| {
                draft
                    .comments
                    .iter()
                    .find(|c| c.covers_line(path, target_side, line))
            })
            .map(|c| c.id.clone())
    }

    pub fn begin_review_comment_for_range(
        &mut self,
        range: &DiffLineRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review_context(cx).is_none() {
            return;
        }
        let files = self
            .peek_active_diff_state(cx)
            .map(|s| s.read(cx).files().to_vec())
            .unwrap_or_default();
        let (side, start, end) = crate::shell::normalize_diff_line_range(range, &files);
        let side_str = match side {
            DiffSide::Original => "original",
            DiffSide::Modified => "modified",
        };
        self.begin_review_comment(
            CommentSelection {
                path: range.path().to_string(),
                side: Some(side_str.to_string()),
                start_line: Some(start as u32),
                end_line: Some(end as u32),
            },
            window,
            cx,
        );
    }

    pub fn jump_to_review_comment(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_edit_review_comment_at(id, None, window, cx);
    }

    pub fn begin_review_comment(
        &mut self,
        selection: CommentSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review_context(cx).is_none() {
            return;
        }
        self.ensure_review_inputs(window, cx);
        let popover = selection.start_line.map(|start| {
            let side = match selection.side.as_deref() {
                Some("original") => DiffSide::Original,
                _ => DiffSide::Modified,
            };
            // Always anchor at the starting line so the add popover aligns with
            // the gutter icon and never jumps to the bottom of a multi-line range.
            let anchor_line = start.max(1) as usize;
            ActiveReviewPopover {
                anchor: DiffLinePosition::new(selection.path.clone(), side, anchor_line),
                mode: ReviewPopoverMode::Compose,
            }
        });
        self.review.pending = Some(selection);
        self.review.pending_extra_snippets.clear();
        self.review.appending_snippet_target = None;
        self.review.editing_comment_id = None;
        self.review.pending_severity = ReviewSeverity::Suggestion;
        self.review.pending_category = ReviewCategory::General;
        self.review.active_popover = popover.clone();
        self.review.pending_clear_comment_input = false;
        self.review.pending_set_comment_input = None;
        if let Some(pop) = popover {
            self.set_code_cursor(pop.anchor, cx);
        }
        if let Some(input) = self.review.comment_input.clone() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
            input.read(cx).focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    pub fn begin_edit_review_comment(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_edit_review_comment_at(id, None, window, cx);
    }

    pub(crate) fn begin_edit_review_comment_at(
        &mut self,
        id: String,
        anchor_override: Option<DiffLinePosition>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let Some(existing) = self
            .review
            .drafts
            .get(&context.key)
            .and_then(|draft| draft.comments.iter().find(|comment| comment.id == id))
            .cloned()
        else {
            return;
        };
        let switched_file =
            self.active_code_file_path(cx).as_deref() != Some(existing.path.as_str());
        if switched_file {
            let target = PathBuf::from(&existing.path);
            if context.pair.is_some() {
                self.select_comparison_path(target, cx);
            } else {
                self.select_commit_path(target, cx);
            }
        }
        self.ensure_review_inputs(window, cx);
        self.review.pending = Some(CommentSelection {
            path: existing.path.clone(),
            side: existing.side.clone(),
            start_line: existing.start_line,
            end_line: existing.end_line,
        });
        self.review.editing_comment_id = Some(existing.id);
        self.review.pending_severity = existing.severity;
        self.review.pending_category = existing.category;
        let side = match existing.side.as_deref() {
            Some("original") => DiffSide::Original,
            _ => DiffSide::Modified,
        };
        let start = existing.start_line.unwrap_or(1).max(1) as usize;
        let anchor = anchor_override.unwrap_or_else(|| DiffLinePosition::new(existing.path, side, start));
        let popover = ActiveReviewPopover {
            anchor,
            mode: ReviewPopoverMode::Compose,
        };
        if switched_file {
            self.review.pending_jump_popover = Some(popover);
        } else {
            self.review.active_popover = Some(popover);
        }
        self.review.pending_set_comment_input = Some(existing.body);
        self.review.pending_clear_comment_input = false;
        self.sync_pending_review_popover(window, cx);
        cx.notify();
    }

    pub fn cancel_review_comment(&mut self, cx: &mut Context<Self>) {
        self.review.pending = None;
        self.review.pending_extra_snippets.clear();
        self.review.appending_snippet_target = None;
        self.review.editing_comment_id = None;
        self.review.active_popover = None;
        self.review.pending_clear_comment_input = false;
        self.review.pending_set_comment_input = None;
        if let Some(diff_state) = self.peek_active_diff_state(cx) {
            diff_state.update(cx, |state, cx| state.set_selected_lines(None, cx));
        }
        cx.notify();
    }

    pub fn save_review_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.review.pending.clone() else {
            return;
        };
        let body = self
            .review
            .comment_input
            .clone()
            .map(|input| input.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if body.is_empty() {
            if let Some(input) = self.review.comment_input.clone() {
                input.read(cx).focus_handle(cx).focus(window, cx);
            }
            return;
        }
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let severity = self.review.pending_severity;
        let category = self.review.pending_category;
        let captured_excerpt = self.capture_code_excerpt_from_active_diff(
            &pending.path,
            pending.side.as_deref(),
            pending.start_line,
            pending.end_line,
            cx,
        );
        if let Some(edit_id) = self.review.editing_comment_id.take() {
            let draft = self.review_ensure_draft(&context);
            if let Some(comment) = draft.comments.iter_mut().find(|item| item.id == edit_id) {
                comment.body = body;
                comment.severity = severity;
                comment.category = category;
                if comment
                    .code_excerpt
                    .as_deref()
                    .is_none_or(|s| s.trim().is_empty())
                {
                    comment.code_excerpt = captured_excerpt;
                }
            }
            draft.updated_at = now_ts();
        } else {
            let target_author = self.resolve_comment_target_author(&context, cx);
            let comment = ReviewComment {
                id: new_ledger_id(),
                path: pending.path,
                side: pending.side,
                start_line: pending.start_line,
                end_line: pending.end_line,
                code_excerpt: captured_excerpt,
                extra_snippets: std::mem::take(&mut self.review.pending_extra_snippets),
                severity,
                category,
                body,
                target_author,
                resolved: false,
                created_at: now_ts(),
            };
            let draft = self.review_ensure_draft(&context);
            draft.comments.push(comment);
            draft.updated_at = now_ts();
        }
        self.review.pending = None;
        self.review.pending_extra_snippets.clear();
        self.review.appending_snippet_target = None;
        self.review.active_popover = None;
        self.review.pending_clear_comment_input = false;
        self.review.pending_set_comment_input = None;
        self.review.annotations_visible = true;
        if let Some(diff_state) = self.peek_active_diff_state(cx) {
            diff_state.update(cx, |state, cx| state.set_selected_lines(None, cx));
        }
        if let Some(input) = self.review.comment_input.clone() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
    }

    pub fn start_append_review_snippet(&mut self, cx: &mut Context<Self>) {
        if let Some(edit_id) = self.review.editing_comment_id.clone() {
            self.review.appending_snippet_target = Some(edit_id);
        } else if self.review.pending.is_some() {
            self.review.appending_snippet_target = Some("__new__".to_owned());
        } else {
            return;
        }
        // Hide the popover temporarily so the user can freely select another code block
        // in the same file or another file and right-click to append it.
        self.review.active_popover = None;
        cx.notify();
    }

    pub fn append_review_snippet_for_range(
        &mut self,
        range: &DiffLineRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let files = self
            .peek_active_diff_state(cx)
            .map(|s| s.read(cx).files().to_vec())
            .unwrap_or_default();
        let (side, start, end) = crate::shell::normalize_diff_line_range(range, &files);
        let side_str = match side {
            DiffSide::Original => "original",
            DiffSide::Modified => "modified",
        };
        let path = range.path().to_string();
        let start_u32 = start as u32;
        let end_u32 = end as u32;
        let excerpt = self.capture_code_excerpt_from_active_diff(
            &path,
            Some(side_str),
            Some(start_u32),
            Some(end_u32),
            cx,
        );
        let snippet = ReviewCodeSnippet {
            path: path.clone(),
            side: Some(side_str.to_owned()),
            start_line: Some(start_u32),
            end_line: Some(end_u32),
            code_excerpt: excerpt,
        };

        let target = self.review.appending_snippet_target.take().or_else(|| {
            self.review.editing_comment_id.clone().or_else(|| {
                self.review
                    .drafts
                    .get(&context.key)
                    .and_then(|d| d.comments.last())
                    .map(|c| c.id.clone())
            })
        });

        match target.as_deref() {
            Some("__new__") => {
                let already_present = self.review.pending.as_ref().is_some_and(|p| {
                    p.path == snippet.path
                        && p.side == snippet.side
                        && p.start_line == snippet.start_line
                        && p.end_line == snippet.end_line
                }) || self.review.pending_extra_snippets.iter().any(|s| {
                    s.path == snippet.path
                        && s.side == snippet.side
                        && s.start_line == snippet.start_line
                        && s.end_line == snippet.end_line
                });
                if !already_present {
                    self.review.pending_extra_snippets.push(snippet);
                }
                let anchor = DiffLinePosition::new(path, side, start.max(1));
                self.review.active_popover = Some(ActiveReviewPopover {
                    anchor,
                    mode: ReviewPopoverMode::Compose,
                });
                cx.notify();
            }
            Some(comment_id) => {
                let cid = comment_id.to_owned();
                if let Some(draft) = self.review.drafts.get_mut(&context.key)
                    && let Some(comment) = draft.comments.iter_mut().find(|c| c.id == cid)
                {
                    let already_present = comment.all_snippets().iter().any(|s| {
                        s.path == snippet.path
                            && s.side == snippet.side
                            && s.start_line == snippet.start_line
                            && s.end_line == snippet.end_line
                    });
                    if !already_present {
                        comment.extra_snippets.push(snippet);
                        draft.updated_at = now_ts();
                    }
                }
                let anchor = DiffLinePosition::new(path, side, start.max(1));
                self.begin_edit_review_comment_at(cid, Some(anchor), window, cx);
            }
            None => {}
        }
    }

    pub fn remove_review_snippet(&mut self, extra_index: usize, cx: &mut Context<Self>) {
        if let Some(edit_id) = self.review.editing_comment_id.clone() {
            if let Some(context) = self.review_context(cx)
                && let Some(draft) = self.review.drafts.get_mut(&context.key)
                && let Some(comment) = draft.comments.iter_mut().find(|c| c.id == edit_id)
                && extra_index < comment.extra_snippets.len()
            {
                comment.extra_snippets.remove(extra_index);
                draft.updated_at = now_ts();
            }
        } else if extra_index < self.review.pending_extra_snippets.len() {
            self.review.pending_extra_snippets.remove(extra_index);
        }
        cx.notify();
    }

    pub fn jump_to_review_snippet(
        &mut self,
        path: String,
        side: DiffSide,
        start_line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let switched_file = self.active_code_file_path(cx).as_deref() != Some(path.as_str());
        if switched_file {
            let target = PathBuf::from(&path);
            if context.pair.is_some() {
                self.select_comparison_path(target, cx);
            } else {
                self.select_commit_path(target, cx);
            }
        }
        let anchor = DiffLinePosition::new(path, side, start_line.max(1));
        let popover = ActiveReviewPopover {
            anchor,
            mode: ReviewPopoverMode::Compose,
        };
        if switched_file {
            self.review.pending_jump_popover = Some(popover);
        } else {
            self.review.active_popover = Some(popover.clone());
            if let Some(diff_state) = self.peek_active_diff_state(cx) {
                let a = popover.anchor.clone();
                diff_state.update(cx, |state, cx| state.scroll_to_line(a, cx));
            }
            self.set_code_cursor(popover.anchor, cx);
        }
        self.sync_pending_review_popover(window, cx);
        cx.notify();
    }

    pub fn toggle_review_comment_resolved(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        if let Some(draft) = self.review.drafts.get_mut(&context.key)
            && let Some(comment) = draft.comments.iter_mut().find(|item| item.id == id)
        {
            comment.resolved = !comment.resolved;
            draft.updated_at = now_ts();
        }
        cx.notify();
    }

    pub fn delete_review_comment(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        if self.review.editing_comment_id.as_deref() == Some(id.as_str()) {
            self.review.editing_comment_id = None;
            self.review.pending = None;
            self.review.active_popover = None;
        }
        if let Some(draft) = self.review.drafts.get_mut(&context.key) {
            draft.comments.retain(|comment| comment.id != id);
            draft.updated_at = now_ts();
            if let Some(active) = self.review.active_popover.as_ref()
                && active.mode == ReviewPopoverMode::View
            {
                let anchor_side = match active.anchor.side() {
                    DiffSide::Original => "original",
                    DiffSide::Modified => "modified",
                };
                let anchor_line = active.anchor.line() as u32;
                let still_covered = draft.comments.iter().any(|c| {
                    if c.path != active.anchor.path().as_str() {
                        return false;
                    }
                    let c_side = match c.side.as_deref() {
                        Some("original") => "original",
                        _ => "modified",
                    };
                    if c_side != anchor_side {
                        return false;
                    }
                    let Some(start) = c.start_line else {
                        return false;
                    };
                    let end = c.end_line.unwrap_or(start).max(start);
                    anchor_line >= start && anchor_line <= end
                });
                if !still_covered {
                    self.review.active_popover = None;
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn capture_code_excerpt_from_active_diff(
        &self,
        path: &str,
        side: Option<&str>,
        start_line: Option<u32>,
        end_line: Option<u32>,
        cx: &App,
    ) -> Option<String> {
        if let Some(diff_state) = self.peek_active_diff_state(cx)
            && let Some(excerpt) = extract_code_excerpt_from_diff_files(
                diff_state.read(cx).files(),
                path,
                side,
                start_line,
                end_line,
            )
        {
            return Some(excerpt);
        }
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let diff = tab_ref
            .comparison_diff()
            .filter(|diff| diff.path == Path::new(path))
            .or_else(|| tab_ref.diff().filter(|diff| diff.path == Path::new(path)))?;
        extract_code_excerpt_from_rows(&diff.rows, side, start_line, end_line)
    }

    pub(crate) fn resolve_comment_target_author(
        &self,
        context: &ReviewContext,
        cx: &App,
    ) -> Option<ReviewAuthorRef> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let oid = context
            .commit_oid
            .or_else(|| context.pair.map(|pair| pair.target))?;
        tab_ref.commit_by_oid(oid).map(|commit| ReviewAuthorRef {
            name: commit.author_name().to_owned(),
            email: commit.author_email().to_owned(),
        })
    }

    pub(crate) fn review_markdown_export_options(
        &self,
    ) -> githunk_plugin_review_api::MarkdownExportOptions {
        githunk_plugin_review_api::markdown_export_options_from_settings(
            &self
                .plugins
                .settings_store()
                .read_view(githunk_plugin_review_api::REVIEW_PLUGIN_ID),
            &githunk_ui::i18n::current(),
        )
    }

    pub fn copy_review_markdown(&mut self, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .review
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let request = self.prepare_review_build_request(&context, &draft, cx);
        let Some(bundle) = self
            .active_tab()
            .and_then(|tab| self.bundle_for_tab(&tab, cx))
            .or_else(|| self.bundle_for_origin(&self.services.router.default_origin()))
        else {
            return;
        };
        let review_store = self.review_store();
        let work_dir = context.work_dir.clone();
        let display_name = self.resolve_review_repo_display_name(
            &context.repo_id,
            context.submodule_path.as_deref(),
            cx,
        );
        let export_options = self.review_markdown_export_options();
        cx.spawn(async move |_, cx| {
            let record = build_review_record_async(request, &bundle, &*review_store).await;
            let excerpts =
                extract_excerpts_async(&bundle, Some(&work_dir), &record.target, &record.comments)
                    .await;
            let markdown = githunk_plugin_review_api::format_review_markdown_with_options(
                &record,
                &display_name,
                &excerpts,
                &export_options,
            );
            cx.update(|cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(markdown));
            });
            githunk_logger::app_log::info("review", "copy-markdown", display_name);
        })
        .detach();
    }

    pub fn copy_review_comment_markdown(&mut self, comment_id: String, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let Some(draft) = self.review.drafts.get(&context.key) else {
            return;
        };
        let Some(comment) = draft.comments.iter().find(|c| c.id == comment_id).cloned() else {
            return;
        };
        let export_options = self.review_markdown_export_options();
        let immediate_excerpt = comment
            .code_excerpt
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.capture_code_excerpt_from_active_diff(
                    &comment.path,
                    comment.side.as_deref(),
                    comment.start_line,
                    comment.end_line,
                    cx,
                )
            });
        if let Some(excerpt) = immediate_excerpt {
            let markdown = githunk_plugin_review_api::format_single_comment_markdown_with_options(
                &context.repo_name,
                &context.target,
                &comment,
                Some(excerpt.as_str()),
                &export_options,
            );
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(markdown));
            githunk_logger::app_log::info(
                "review",
                "copy-comment-markdown",
                format!("{}:{}", context.repo_name, comment.path),
            );
            return;
        }
        let Some(bundle) = self
            .active_tab()
            .and_then(|tab| self.bundle_for_tab(&tab, cx))
            .or_else(|| self.bundle_for_origin(&self.services.router.default_origin()))
        else {
            return;
        };
        let work_dir = context.work_dir;
        let repo_name = context.repo_name;
        let target = context.target;
        cx.spawn(async move |_, cx| {
            let mut excerpts = extract_excerpts_async(
                &bundle,
                Some(&work_dir),
                &target,
                std::slice::from_ref(&comment),
            )
            .await;
            let excerpt = excerpts.remove(&comment.id);
            let markdown = githunk_plugin_review_api::format_single_comment_markdown_with_options(
                &repo_name,
                &target,
                &comment,
                excerpt.as_deref(),
                &export_options,
            );
            cx.update(|cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(markdown));
            });
            githunk_logger::app_log::info(
                "review",
                "copy-comment-markdown",
                format!("{}:{}", repo_name, comment.path),
            );
        })
        .detach();
    }

    pub fn preview_review_markdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .review
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let request = self.prepare_review_build_request(&context, &draft, cx);
        let Some(bundle) = self
            .active_tab()
            .and_then(|tab| self.bundle_for_tab(&tab, cx))
            .or_else(|| self.bundle_for_origin(&self.services.router.default_origin()))
        else {
            return;
        };
        let review_store = self.review_store();
        let host = self.host.clone();
        let work_dir = context.work_dir.clone();
        let display_name = self.resolve_review_repo_display_name(
            &context.repo_id,
            context.submodule_path.as_deref(),
            cx,
        );
        let export_options = self.review_markdown_export_options();
        let window_handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            let record = build_review_record_async(request, &bundle, &*review_store).await;
            let excerpts =
                extract_excerpts_async(&bundle, Some(&work_dir), &record.target, &record.comments)
                    .await;
            let markdown = githunk_plugin_review_api::format_review_markdown_with_options(
                &record,
                &display_name,
                &excerpts,
                &export_options,
            );
            let filename = suggested_review_markdown_filename(&record, &display_name);
            let _ = window_handle.update(cx, |_, window, cx| {
                open_markdown_preview_dialog(display_name, filename, markdown, host, window, cx);
            });
        })
        .detach();
    }

    pub fn export_review_markdown_file(&mut self, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .review
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let request = self.prepare_review_build_request(&context, &draft, cx);
        let Some(bundle) = self
            .active_tab()
            .and_then(|tab| self.bundle_for_tab(&tab, cx))
            .or_else(|| self.bundle_for_origin(&self.services.router.default_origin()))
        else {
            return;
        };
        let review_store = self.review_store();
        let host = self.host.clone();
        let work_dir = context.work_dir.clone();
        let display_name = self.resolve_review_repo_display_name(
            &context.repo_id,
            context.submodule_path.as_deref(),
            cx,
        );
        let export_options = self.review_markdown_export_options();
        cx.spawn(async move |_, cx| {
            let record = build_review_record_async(request, &bundle, &*review_store).await;
            let excerpts =
                extract_excerpts_async(&bundle, Some(&work_dir), &record.target, &record.comments)
                    .await;
            let markdown = githunk_plugin_review_api::format_review_markdown_with_options(
                &record,
                &display_name,
                &excerpts,
                &export_options,
            );
            let filename = suggested_review_markdown_filename(&record, &display_name);
            cx.update(|cx| {
                export_markdown_bytes_to_downloads(filename, markdown.into_bytes(), host, cx);
            });
        })
        .detach();
    }
}

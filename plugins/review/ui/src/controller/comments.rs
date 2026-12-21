use std::path::PathBuf;
use std::rc::Rc;

use githunk_plugin_api::{DiffAnchor, DiffLineSide};
use githunk_plugin_review_api::{
    ActiveReviewPopover, MarkdownExportOptions, ReviewAuthorRef, ReviewCategory, ReviewCodeSnippet,
    ReviewComment, ReviewPopoverMode, ReviewSeverity, format_review_markdown_with_options,
    format_single_comment_markdown_with_options, markdown_export_options_from_settings,
    new_ledger_id, suggested_review_markdown_filename,
};
use gpui_kit::component::diff::{DiffLinePosition, DiffSide};
use gpui_kit::{App, Context, Focusable, Window};

use super::{
    CommentSelection, ReviewController, build_review_record_async,
    export_markdown_bytes_to_downloads, extract_excerpts_async, from_plugin_side, new_draft,
    now_ts, open_markdown_preview_dialog, to_plugin_side,
};

impl ReviewController {
    pub fn sync_pending_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_popover.is_some() || self.pending.is_some() {
            self.ensure_inputs(window, cx);
            if std::mem::take(&mut self.pending_clear_comment_input)
                && let Some(input) = self.comment_input.clone()
            {
                input.update(cx, |input, cx| input.set_value("", window, cx));
                input.read(cx).focus_handle(cx).focus(window, cx);
            }
            if let Some(text) = self.pending_set_comment_input.take()
                && let Some(input) = self.comment_input.clone()
            {
                input.update(cx, |input, cx| input.set_value(text, window, cx));
                input.read(cx).focus_handle(cx).focus(window, cx);
            }
        } else {
            self.pending_clear_comment_input = false;
            self.pending_set_comment_input = None;
        }

        if let Some(jump) = self.pending_jump_popover.clone()
            && let Some(host) = self.diff_host.as_ref()
            && host.active_code_file_path(cx).as_deref() == Some(jump.anchor.path().as_str())
            && host.scroll_and_focus_code_line(
                jump.anchor.path().as_str(),
                to_plugin_side(jump.anchor.side()),
                jump.anchor.line(),
                cx,
            )
        {
            self.active_popover = Some(jump);
            self.pending_jump_popover = None;
        }
    }

    pub fn open_popover(
        &mut self,
        anchor: DiffLinePosition,
        mode: ReviewPopoverMode,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if mode == ReviewPopoverMode::View {
            self.pending = None;
            self.editing_comment_id = None;
        }
        self.active_popover = Some(ActiveReviewPopover { anchor, mode });
        self.notify_all(cx);
    }

    pub fn close_popover(&mut self, cx: &mut Context<Self>) {
        self.active_popover = None;
        self.pending = None;
        self.pending_extra_snippets.clear();
        self.appending_snippet_target = None;
        self.editing_comment_id = None;
        self.pending_clear_comment_input = false;
        self.pending_set_comment_input = None;
        self.pending_jump_popover = None;
        if let Some(host) = self.diff_host.as_ref() {
            host.clear_diff_selection(cx);
        }
        self.notify_all(cx);
    }

    pub fn toggle_gutter_popover(
        &mut self,
        pos: DiffLinePosition,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open {
            if let Some(host) = self.diff_host.as_ref() {
                host.set_code_cursor(
                    pos.path().as_str(),
                    to_plugin_side(pos.side()),
                    pos.line(),
                    cx,
                );
            }
            if let Some(comment_id) = self.first_comment_covering(&pos, cx) {
                self.begin_edit_comment_at(comment_id, Some(pos), window, cx);
            } else {
                self.open_popover(pos, ReviewPopoverMode::View, window, cx);
            }
        } else if self
            .active_popover
            .as_ref()
            .is_some_and(|active| active.anchor == pos)
        {
            self.close_popover(cx);
        }
    }

    fn first_comment_covering(&self, pos: &DiffLinePosition, cx: &App) -> Option<String> {
        let context = self.review_context(cx)?;
        let draft = self.drafts.get(&context.key)?;
        let target_side = match pos.side() {
            DiffSide::Original => "original",
            DiffSide::Modified => "modified",
        };
        let line = pos.line() as u32;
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

    pub fn begin_comment_for_anchor(
        &mut self,
        anchor: &DiffAnchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review_context(cx).is_none() {
            return;
        }
        let raw_side = anchor.side;
        let raw_start = anchor.start_line.max(1) as usize;
        let raw_end = anchor.end_line.max(1) as usize;
        let (side, start, end) = match self.diff_host.as_ref() {
            Some(host) => {
                host.normalize_diff_range(&anchor.file_path, raw_side, raw_start, raw_end, cx)
            }
            None => (raw_side, raw_start.min(raw_end), raw_start.max(raw_end)),
        };
        let side_str = match side {
            DiffLineSide::Original => "original",
            DiffLineSide::Modified => "modified",
        };
        self.begin_comment(
            CommentSelection {
                path: anchor.file_path.clone(),
                side: Some(side_str.to_owned()),
                start_line: Some(start as u32),
                end_line: Some(end as u32),
            },
            window,
            cx,
        );
    }

    pub fn begin_comment_for_active_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self
            .diff_host
            .as_ref()
            .and_then(|host| host.active_code_file_path(cx))
        else {
            return;
        };
        self.begin_comment(
            CommentSelection {
                path,
                side: None,
                start_line: None,
                end_line: None,
            },
            window,
            cx,
        );
    }

    pub fn jump_to_comment(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_edit_comment_at(id, None, window, cx);
    }

    pub fn begin_comment(
        &mut self,
        selection: CommentSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review_context(cx).is_none() {
            return;
        }
        self.ensure_inputs(window, cx);
        let popover = selection.start_line.map(|start| {
            let side = match selection.side.as_deref() {
                Some("original") => DiffSide::Original,
                _ => DiffSide::Modified,
            };
            let anchor_line = start.max(1) as usize;
            ActiveReviewPopover {
                anchor: DiffLinePosition::new(selection.path.clone(), side, anchor_line),
                mode: ReviewPopoverMode::Compose,
            }
        });
        self.pending = Some(selection);
        self.pending_extra_snippets.clear();
        self.appending_snippet_target = None;
        self.editing_comment_id = None;
        self.pending_severity = ReviewSeverity::Suggestion;
        self.pending_category = ReviewCategory::General;
        self.active_popover = popover.clone();
        self.pending_clear_comment_input = false;
        self.pending_set_comment_input = None;
        if let Some(pop) = popover
            && let Some(host) = self.diff_host.as_ref()
        {
            host.set_code_cursor(
                pop.anchor.path().as_str(),
                to_plugin_side(pop.anchor.side()),
                pop.anchor.line(),
                cx,
            );
        }
        if let Some(input) = self.comment_input.clone() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
            input.read(cx).focus_handle(cx).focus(window, cx);
        }
        self.notify_all(cx);
    }

    pub fn begin_edit_comment(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_edit_comment_at(id, None, window, cx);
    }

    pub(crate) fn begin_edit_comment_at(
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
            .drafts
            .get(&context.key)
            .and_then(|draft| draft.comments.iter().find(|comment| comment.id == id))
            .cloned()
        else {
            return;
        };
        let active_path = self
            .diff_host
            .as_ref()
            .and_then(|host| host.active_code_file_path(cx));
        let switched_file = active_path.as_deref() != Some(existing.path.as_str());
        if switched_file
            && let Some(host) = self.diff_host.as_ref()
        {
            host.select_diff_file(PathBuf::from(&existing.path), context.pair.is_some(), cx);
        }
        self.ensure_inputs(window, cx);
        self.pending = Some(CommentSelection {
            path: existing.path.clone(),
            side: existing.side.clone(),
            start_line: existing.start_line,
            end_line: existing.end_line,
        });
        self.editing_comment_id = Some(existing.id);
        self.pending_severity = existing.severity;
        self.pending_category = existing.category;
        let side = match existing.side.as_deref() {
            Some("original") => DiffSide::Original,
            _ => DiffSide::Modified,
        };
        let start = existing.start_line.unwrap_or(1).max(1) as usize;
        let anchor =
            anchor_override.unwrap_or_else(|| DiffLinePosition::new(existing.path, side, start));
        let popover = ActiveReviewPopover {
            anchor,
            mode: ReviewPopoverMode::Compose,
        };
        if switched_file {
            self.pending_jump_popover = Some(popover);
        } else {
            self.active_popover = Some(popover);
        }
        self.pending_set_comment_input = Some(existing.body);
        self.pending_clear_comment_input = false;
        self.sync_pending_popover(window, cx);
        self.notify_all(cx);
    }

    pub fn cancel_comment(&mut self, cx: &mut Context<Self>) {
        self.pending = None;
        self.pending_extra_snippets.clear();
        self.appending_snippet_target = None;
        self.editing_comment_id = None;
        self.active_popover = None;
        self.pending_clear_comment_input = false;
        self.pending_set_comment_input = None;
        if let Some(host) = self.diff_host.as_ref() {
            host.clear_diff_selection(cx);
        }
        self.notify_all(cx);
    }

    pub fn save_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.pending.clone() else {
            return;
        };
        let body = self
            .comment_input
            .clone()
            .map(|input| input.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if body.is_empty() {
            if let Some(input) = self.comment_input.clone() {
                input.read(cx).focus_handle(cx).focus(window, cx);
            }
            return;
        }
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let severity = self.pending_severity;
        let category = self.pending_category;
        let captured_excerpt = self.diff_host.as_ref().and_then(|host| {
            host.capture_active_diff_excerpt(
                &pending.path,
                pending.side.as_deref(),
                pending.start_line,
                pending.end_line,
                cx,
            )
        });
        if let Some(edit_id) = self.editing_comment_id.take() {
            let draft = self.ensure_draft(&context);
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
            let target_author =
                context
                    .diff
                    .target_author
                    .as_ref()
                    .map(|(name, email)| ReviewAuthorRef {
                        name: name.clone(),
                        email: email.clone(),
                    });
            let comment = ReviewComment {
                id: new_ledger_id(),
                path: pending.path,
                side: pending.side,
                start_line: pending.start_line,
                end_line: pending.end_line,
                code_excerpt: captured_excerpt,
                extra_snippets: std::mem::take(&mut self.pending_extra_snippets),
                severity,
                category,
                body,
                target_author,
                resolved: false,
                created_at: now_ts(),
            };
            let draft = self.ensure_draft(&context);
            draft.comments.push(comment);
            draft.updated_at = now_ts();
        }
        self.pending = None;
        self.pending_extra_snippets.clear();
        self.appending_snippet_target = None;
        self.active_popover = None;
        self.pending_clear_comment_input = false;
        self.pending_set_comment_input = None;
        self.annotations_visible = true;
        if let Some(host) = self.diff_host.as_ref() {
            host.clear_diff_selection(cx);
        }
        if let Some(input) = self.comment_input.clone() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.notify_all(cx);
    }

    pub fn start_append_snippet(&mut self, cx: &mut Context<Self>) {
        if let Some(edit_id) = self.editing_comment_id.clone() {
            self.appending_snippet_target = Some(edit_id);
        } else if self.pending.is_some() {
            self.appending_snippet_target = Some("__new__".to_owned());
        } else {
            return;
        }
        self.active_popover = None;
        self.notify_all(cx);
    }

    pub fn append_snippet_for_anchor(
        &mut self,
        anchor: &DiffAnchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let raw_side = anchor.side;
        let raw_start = anchor.start_line.max(1) as usize;
        let raw_end = anchor.end_line.max(1) as usize;
        let (side, start, end) = match self.diff_host.as_ref() {
            Some(host) => {
                host.normalize_diff_range(&anchor.file_path, raw_side, raw_start, raw_end, cx)
            }
            None => (raw_side, raw_start.min(raw_end), raw_start.max(raw_end)),
        };
        let side_str = match side {
            DiffLineSide::Original => "original",
            DiffLineSide::Modified => "modified",
        };
        let path = anchor.file_path.clone();
        let start_u32 = start as u32;
        let end_u32 = end as u32;
        let excerpt = self.diff_host.as_ref().and_then(|host| {
            host.capture_active_diff_excerpt(
                &path,
                Some(side_str),
                Some(start_u32),
                Some(end_u32),
                cx,
            )
        });
        let snippet = ReviewCodeSnippet {
            path: path.clone(),
            side: Some(side_str.to_owned()),
            start_line: Some(start_u32),
            end_line: Some(end_u32),
            code_excerpt: excerpt,
        };

        let target = self.appending_snippet_target.take().or_else(|| {
            self.editing_comment_id.clone().or_else(|| {
                self.drafts
                    .get(&context.key)
                    .and_then(|d| d.comments.last())
                    .map(|c| c.id.clone())
            })
        });

        match target.as_deref() {
            Some("__new__") => {
                let already_present = self.pending.as_ref().is_some_and(|p| {
                    p.path == snippet.path
                        && p.side == snippet.side
                        && p.start_line == snippet.start_line
                        && p.end_line == snippet.end_line
                }) || self.pending_extra_snippets.iter().any(|s| {
                    s.path == snippet.path
                        && s.side == snippet.side
                        && s.start_line == snippet.start_line
                        && s.end_line == snippet.end_line
                });
                if !already_present {
                    self.pending_extra_snippets.push(snippet);
                }
                let anchor_pos = DiffLinePosition::new(path, from_plugin_side(side), start.max(1));
                self.active_popover = Some(ActiveReviewPopover {
                    anchor: anchor_pos,
                    mode: ReviewPopoverMode::Compose,
                });
                self.notify_all(cx);
            }
            Some(comment_id) => {
                let cid = comment_id.to_owned();
                if let Some(draft) = self.drafts.get_mut(&context.key)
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
                let anchor_pos = DiffLinePosition::new(path, from_plugin_side(side), start.max(1));
                self.begin_edit_comment_at(cid, Some(anchor_pos), window, cx);
            }
            None => {}
        }
    }

    pub fn remove_snippet(&mut self, extra_index: usize, cx: &mut Context<Self>) {
        if let Some(edit_id) = self.editing_comment_id.clone() {
            if let Some(context) = self.review_context(cx)
                && let Some(draft) = self.drafts.get_mut(&context.key)
                && let Some(comment) = draft.comments.iter_mut().find(|c| c.id == edit_id)
                && extra_index < comment.extra_snippets.len()
            {
                comment.extra_snippets.remove(extra_index);
                draft.updated_at = now_ts();
            }
        } else if extra_index < self.pending_extra_snippets.len() {
            self.pending_extra_snippets.remove(extra_index);
        }
        self.notify_all(cx);
    }

    pub fn jump_to_snippet(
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
        let active_path = self
            .diff_host
            .as_ref()
            .and_then(|host| host.active_code_file_path(cx));
        let switched_file = active_path.as_deref() != Some(path.as_str());
        if switched_file
            && let Some(host) = self.diff_host.as_ref()
        {
            host.select_diff_file(PathBuf::from(&path), context.pair.is_some(), cx);
        }
        let anchor = DiffLinePosition::new(path, side, start_line.max(1));
        let popover = ActiveReviewPopover {
            anchor,
            mode: ReviewPopoverMode::Compose,
        };
        if switched_file {
            self.pending_jump_popover = Some(popover);
        } else {
            self.active_popover = Some(popover.clone());
            if let Some(host) = self.diff_host.as_ref() {
                host.scroll_and_focus_code_line(
                    popover.anchor.path().as_str(),
                    to_plugin_side(popover.anchor.side()),
                    popover.anchor.line(),
                    cx,
                );
            }
        }
        self.sync_pending_popover(window, cx);
        self.notify_all(cx);
    }

    pub fn toggle_comment_resolved(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        if let Some(draft) = self.drafts.get_mut(&context.key)
            && let Some(comment) = draft.comments.iter_mut().find(|item| item.id == id)
        {
            comment.resolved = !comment.resolved;
            draft.updated_at = now_ts();
        }
        self.notify_all(cx);
    }

    pub fn delete_comment(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        if self.editing_comment_id.as_deref() == Some(id.as_str()) {
            self.editing_comment_id = None;
            self.pending = None;
            self.active_popover = None;
        }
        if let Some(draft) = self.drafts.get_mut(&context.key) {
            draft.comments.retain(|comment| comment.id != id);
            draft.updated_at = now_ts();
            if let Some(active) = self.active_popover.as_ref()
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
                    self.active_popover = None;
                }
            }
        }
        self.notify_all(cx);
    }

    pub(crate) fn markdown_export_options(&self) -> MarkdownExportOptions {
        let locale = rust_i18n::locale();
        markdown_export_options_from_settings(&self.settings, &locale)
    }

    pub fn copy_review_markdown(&mut self, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let request = self.prepare_build_request(&context, &draft, true);
        let Some(bundle) = self.bundle_for_origin(&context.diff.origin) else {
            return;
        };
        let review_store = Rc::clone(&self.store);
        let work_dir = context.work_dir.clone();
        let display_name = context.repo_name.clone();
        let export_options = self.markdown_export_options();
        cx.spawn(async move |_, cx| {
            let record = build_review_record_async(request, &bundle, &*review_store).await;
            let excerpts =
                extract_excerpts_async(&bundle, Some(&work_dir), &record.target, &record.comments)
                    .await;
            let markdown = format_review_markdown_with_options(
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

    pub fn copy_comment_markdown(&mut self, comment_id: String, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let Some(draft) = self.drafts.get(&context.key) else {
            return;
        };
        let Some(comment) = draft.comments.iter().find(|c| c.id == comment_id).cloned() else {
            return;
        };
        let export_options = self.markdown_export_options();
        let immediate_excerpt = comment
            .code_excerpt
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.diff_host.as_ref().and_then(|host| {
                    host.capture_active_diff_excerpt(
                        &comment.path,
                        comment.side.as_deref(),
                        comment.start_line,
                        comment.end_line,
                        cx,
                    )
                })
            });
        if let Some(excerpt) = immediate_excerpt {
            let markdown = format_single_comment_markdown_with_options(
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
        let Some(bundle) = self.bundle_for_origin(&context.diff.origin) else {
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
            let markdown = format_single_comment_markdown_with_options(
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
        let Some(host_service) = self.diff_host.as_ref().map(|h| h.host()) else {
            return;
        };
        let draft = self
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let request = self.prepare_build_request(&context, &draft, true);
        let Some(bundle) = self.bundle_for_origin(&context.diff.origin) else {
            return;
        };
        let review_store = Rc::clone(&self.store);
        let work_dir = context.work_dir.clone();
        let display_name = context.repo_name.clone();
        let export_options = self.markdown_export_options();
        let window_handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            let record = build_review_record_async(request, &bundle, &*review_store).await;
            let excerpts =
                extract_excerpts_async(&bundle, Some(&work_dir), &record.target, &record.comments)
                    .await;
            let markdown = format_review_markdown_with_options(
                &record,
                &display_name,
                &excerpts,
                &export_options,
            );
            let filename = suggested_review_markdown_filename(&record, &display_name);
            let _ = window_handle.update(cx, |_, window, cx| {
                open_markdown_preview_dialog(
                    display_name,
                    filename,
                    markdown,
                    host_service,
                    window,
                    cx,
                );
            });
        })
        .detach();
    }

    pub fn export_review_markdown_file(&mut self, cx: &mut Context<Self>) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let Some(host_service) = self.diff_host.as_ref().map(|h| h.host()) else {
            return;
        };
        let draft = self
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let request = self.prepare_build_request(&context, &draft, true);
        let Some(bundle) = self.bundle_for_origin(&context.diff.origin) else {
            return;
        };
        let review_store = Rc::clone(&self.store);
        let work_dir = context.work_dir.clone();
        let display_name = context.repo_name.clone();
        let export_options = self.markdown_export_options();
        cx.spawn(async move |_, cx| {
            let record = build_review_record_async(request, &bundle, &*review_store).await;
            let excerpts =
                extract_excerpts_async(&bundle, Some(&work_dir), &record.target, &record.comments)
                    .await;
            let markdown = format_review_markdown_with_options(
                &record,
                &display_name,
                &excerpts,
                &export_options,
            );
            let filename = suggested_review_markdown_filename(&record, &display_name);
            cx.update(|cx| {
                export_markdown_bytes_to_downloads(
                    filename,
                    markdown.into_bytes(),
                    host_service,
                    cx,
                );
            });
        })
        .detach();
    }
}

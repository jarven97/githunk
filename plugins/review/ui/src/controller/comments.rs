use std::path::PathBuf;
use std::rc::Rc;

use githunk_plugin_api::{DiffAnchor, DiffLinePosition, DiffSide};
use githunk_plugin_review_api::{
    MarkdownExportOptions, ReviewAuthorRef, ReviewComment, format_review_markdown_with_options,
    format_single_comment_markdown_with_options, new_ledger_id, suggested_review_markdown_filename,
};
use gpui_kit::{Context, Focusable, Window};

use crate::{ActiveDiffPopover, DiffPopoverMode, markdown_export_options_from_settings};

use super::{
    CommentSelection, ReviewController, build_review_record_async, extract_excerpts_async,
    new_draft, now_ts,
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
            && host.active_code_file_path(cx).as_deref() == Some(jump.anchor.path())
            && host.scroll_and_focus_code_line(
                jump.anchor.path(),
                jump.anchor.side(),
                jump.anchor.line(),
                cx,
            )
        {
            if jump.mode == DiffPopoverMode::View {
                self.pending_focus_inline_card = true;
            }
            self.active_popover = Some(jump);
            self.pending_jump_popover = None;
        }
    }

    pub fn open_popover(
        &mut self,
        anchor: DiffLinePosition,
        mode: DiffPopoverMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if mode == DiffPopoverMode::View {
            self.pending = None;
            self.editing_comment_id = None;
            self.pending_focus_inline_card = true;
            if let Some(card) = self.inline_card_view.clone() {
                card.read(cx).focus_handle().clone().focus(window, cx);
            }
        } else {
            self.pending_focus_inline_card = false;
        }
        self.active_popover = Some(ActiveDiffPopover { anchor, mode });
        self.notify_all(cx);
    }

    pub fn close_popover(&mut self, cx: &mut Context<Self>) {
        self.active_popover = None;
        self.pending = None;
        self.editing_comment_id = None;
        self.pending_focus_inline_card = false;
        self.pending_clear_comment_input = false;
        self.pending_set_comment_input = None;
        self.pending_jump_popover = None;
        if let Some(card) = self.inline_card_view.clone() {
            card.update(cx, |view, cx| view.clear(cx));
        }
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
                host.set_code_cursor(pos.path(), pos.side(), pos.line(), cx);
            }
            self.open_popover(pos, DiffPopoverMode::View, window, cx);
        } else if self
            .active_popover
            .as_ref()
            .is_some_and(|active| active.anchor == pos)
        {
            self.close_popover(cx);
        }
    }

    pub fn apply_comment_suggestion(
        &mut self,
        comment_id: String,
        replacement: String,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let Some(comment) = self
            .drafts
            .get(&context.key)
            .and_then(|d| d.comments.iter().find(|c| c.id == comment_id))
            .cloned()
        else {
            return;
        };
        let Some(host) = self.diff_host.clone() else {
            return;
        };
        let Some(raw_start) = comment.start_line else {
            return;
        };
        let start = raw_start.max(1) as usize;
        let end = comment.end_line.unwrap_or(raw_start).max(raw_start) as usize;
        let excerpt = comment
            .code_excerpt
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                host.capture_active_diff_excerpt(
                    &comment.path,
                    comment.side.as_deref(),
                    comment.start_line,
                    comment.end_line,
                    cx,
                )
            });
        let expected_lines: Vec<String> = excerpt
            .as_deref()
            .map(|text| {
                text.replace("\r\n", "\n")
                    .split('\n')
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        match host.apply_working_tree_line_replacement(
            &comment.path,
            start,
            end,
            &expected_lines,
            &replacement,
            cx,
        ) {
            Ok(()) => {
                if let Some(draft) = self.drafts.get_mut(&context.key)
                    && let Some(item) = draft.comments.iter_mut().find(|c| c.id == comment_id)
                {
                    item.resolved = true;
                    draft.updated_at = now_ts();
                }
                host.show_tab_notice(rust_i18n::t!("popover.suggestion_applied").into_owned(), cx);
                self.notify_all(cx);
            }
            Err(err) => {
                host.show_tab_notice(err, cx);
            }
        }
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
            DiffSide::Original => "original",
            DiffSide::Modified => "modified",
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
        if switched_file && let Some(host) = self.diff_host.as_ref() {
            host.select_diff_file(PathBuf::from(&existing.path), context.pair.is_some(), cx);
        }
        let side = match existing.side.as_deref() {
            Some("original") => DiffSide::Original,
            _ => DiffSide::Modified,
        };
        let start = existing.start_line.unwrap_or(1).max(1);
        let end = existing.end_line.unwrap_or(start).max(start) as usize;
        let anchor = DiffLinePosition::new(existing.path, side, end);
        let popover = ActiveDiffPopover {
            anchor: anchor.clone(),
            mode: DiffPopoverMode::View,
        };
        self.pending = None;
        self.editing_comment_id = None;
        if switched_file {
            self.pending_jump_popover = Some(popover);
        } else {
            self.active_popover = Some(popover);
            self.pending_focus_inline_card = true;
            if let Some(host) = self.diff_host.as_ref() {
                host.scroll_and_focus_code_line(anchor.path(), anchor.side(), anchor.line(), cx);
            }
        }
        self.sync_pending_popover(window, cx);
        self.notify_all(cx);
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
            let end = selection.end_line.unwrap_or(start).max(start);
            let anchor_line = end.max(1) as usize;
            ActiveDiffPopover {
                anchor: DiffLinePosition::new(selection.path.clone(), side, anchor_line),
                mode: DiffPopoverMode::Compose,
            }
        });
        self.pending = Some(selection);
        self.editing_comment_id = None;
        self.active_popover = popover.clone();
        self.pending_clear_comment_input = false;
        self.pending_set_comment_input = None;
        if let Some(pop) = popover
            && let Some(host) = self.diff_host.as_ref()
        {
            host.set_code_cursor(pop.anchor.path(), pop.anchor.side(), pop.anchor.line(), cx);
        }
        if let Some(input) = self.comment_input.clone() {
            input.update(cx, |input, cx| {
                input.set_auto_grow(
                    githunk_comment_ui::DEFAULT_COMPOSER_MIN_ROWS,
                    githunk_comment_ui::DEFAULT_COMPOSER_MAX_ROWS,
                    cx,
                );
                input.set_value("", window, cx);
            });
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
        if switched_file && let Some(host) = self.diff_host.as_ref() {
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
        let side = match existing.side.as_deref() {
            Some("original") => DiffSide::Original,
            _ => DiffSide::Modified,
        };
        let start = existing.start_line.unwrap_or(1).max(1);
        let end = existing.end_line.unwrap_or(start).max(start).max(1) as usize;
        let anchor =
            anchor_override.unwrap_or_else(|| DiffLinePosition::new(existing.path, side, end));
        let popover = ActiveDiffPopover {
            anchor,
            mode: DiffPopoverMode::Compose,
        };
        if switched_file {
            self.pending_jump_popover = Some(popover);
        } else {
            self.active_popover = Some(popover);
        }
        self.pending_set_comment_input = Some(existing.body);
        self.pending_clear_comment_input = false;
        if let Some(input) = self.comment_input.clone() {
            input.update(cx, |input, cx| {
                input.set_auto_grow(
                    githunk_comment_ui::DEFAULT_COMPOSER_MIN_ROWS,
                    githunk_comment_ui::DEFAULT_COMPOSER_MAX_ROWS,
                    cx,
                );
            });
        }
        self.sync_pending_popover(window, cx);
        self.notify_all(cx);
    }

    pub fn cancel_comment(&mut self, cx: &mut Context<Self>) {
        self.pending = None;
        self.editing_comment_id = None;
        self.active_popover = None;
        self.pending_focus_inline_card = false;
        self.pending_clear_comment_input = false;
        self.pending_set_comment_input = None;
        if let Some(card) = self.inline_card_view.clone() {
            card.update(cx, |view, cx| view.clear(cx));
        }
        if let Some(host) = self.diff_host.as_ref() {
            host.clear_diff_selection(cx);
        }
        if let Some(input) = self.comment_input.clone() {
            input.update(cx, |input, cx| {
                input.set_auto_grow(
                    githunk_comment_ui::DEFAULT_COMPOSER_MIN_ROWS,
                    githunk_comment_ui::DEFAULT_COMPOSER_MAX_ROWS,
                    cx,
                );
            });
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
        self.active_popover = None;
        self.pending_clear_comment_input = false;
        self.pending_set_comment_input = None;
        self.annotations_visible = true;
        if let Some(host) = self.diff_host.as_ref() {
            host.clear_diff_selection(cx);
        }
        if let Some(input) = self.comment_input.clone() {
            input.update(cx, |input, cx| {
                input.set_auto_grow(
                    githunk_comment_ui::DEFAULT_COMPOSER_MIN_ROWS,
                    githunk_comment_ui::DEFAULT_COMPOSER_MAX_ROWS,
                    cx,
                );
                input.set_value("", window, cx);
            });
        }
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
            self.dirty_draft_keys.insert(context.key);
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
            self.dirty_draft_keys.insert(context.key.clone());
            if let Some(active) = self.active_popover.as_ref()
                && active.mode == DiffPopoverMode::View
            {
                let anchor_side = match active.anchor.side() {
                    DiffSide::Original => "original",
                    DiffSide::Modified => "modified",
                };
                let anchor_line = active.anchor.line() as u32;
                let still_covered = draft.comments.iter().any(|c| {
                    if c.path != active.anchor.path() {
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
        let preferred_dir = self.preferred_export_dir();
        let ctrl_weak = cx.weak_entity();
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
            let async_cx = cx.clone();
            let _ = window_handle.update(cx, |_, window, cx| {
                let labels = githunk_plugin_api::MarkdownPreviewLabels {
                    dialog_title: rust_i18n::t!("runtime.preview_title", name = display_name)
                        .into_owned(),
                    copy: rust_i18n::t!("runtime.copy_markdown").into_owned(),
                    export: rust_i18n::t!("runtime.export_markdown").into_owned(),
                    close: rust_i18n::t!("runtime.dismiss").into_owned(),
                };
                let cb: githunk_plugin_api::ExportResultCallback = Rc::new(move |res| {
                    let msg = match res {
                        Ok(dest) => {
                            let path_str = dest.display().to_string();
                            githunk_logger::app_log::info("review", "export", path_str.clone());
                            rust_i18n::t!("runtime.exported_to", path = path_str).into_owned()
                        }
                        Err((dest, error)) => {
                            githunk_logger::app_log::warn(
                                "review",
                                "export-failed",
                                format!("{}: {error}", dest.display()),
                            );
                            rust_i18n::t!("runtime.export_failed", error = error).into_owned()
                        }
                    };
                    async_cx.update(|cx| {
                        let _ = ctrl_weak.update(cx, |ctrl, cx| ctrl.notify_toast(msg, cx));
                    });
                });
                githunk_plugin_api::open_markdown_preview_dialog_with_dir(
                    "review",
                    "review",
                    preferred_dir,
                    filename,
                    markdown,
                    labels,
                    host_service,
                    Some(cb),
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
        let preferred_dir = self.preferred_export_dir();
        let ctrl_weak = cx.weak_entity();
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
            let async_cx = cx.clone();
            cx.update(|cx| {
                let cb: githunk_plugin_api::ExportResultCallback = Rc::new(move |res| {
                    let msg = match res {
                        Ok(dest) => {
                            let path_str = dest.display().to_string();
                            githunk_logger::app_log::info("review", "export", path_str.clone());
                            rust_i18n::t!("runtime.exported_to", path = path_str).into_owned()
                        }
                        Err((dest, error)) => {
                            githunk_logger::app_log::warn(
                                "review",
                                "export-failed",
                                format!("{}: {error}", dest.display()),
                            );
                            rust_i18n::t!("runtime.export_failed", error = error).into_owned()
                        }
                    };
                    async_cx.update(|cx| {
                        let _ = ctrl_weak.update(cx, |ctrl, cx| ctrl.notify_toast(msg, cx));
                    });
                });
                githunk_plugin_api::export_file_bytes_to_dir_or_prompt(
                    "review",
                    preferred_dir,
                    filename,
                    markdown.into_bytes(),
                    host_service,
                    Some(cb),
                    cx,
                );
            });
        })
        .detach();
    }
}

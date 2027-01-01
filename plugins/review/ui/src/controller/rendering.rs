use std::rc::Rc;

use githunk_plugin_api::{
    DiffInlineSlotAnchor, DiffLineRange, DiffOverlayLayer, DiffSide, GutterMarkerRenderFn,
    InlineWidgetRenderFn,
};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Window, div};

use crate::{
    ApplySuggestionCallback, DiffPopoverMode, ReviewAnnotationData, ReviewBarCallbacks,
    ReviewBarProps, ReviewInspectorRenderer, ReviewOverlayContext, ReviewPopoverComposerData,
};

use super::{CommentSelection, ReviewController};

fn lines_from_excerpt(excerpt: Option<String>) -> Vec<String> {
    excerpt
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.replace("\r\n", "\n")
                .split('\n')
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

impl ReviewController {
    pub fn build_diff_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<DiffOverlayLayer> {
        self.sync_pending_popover(window, cx);
        let context = self.review_context(cx)?;
        let colors = cx.theme().colors;
        let comments = self
            .drafts
            .get(&context.key)
            .map(|draft| draft.comments.clone())
            .unwrap_or_default();
        let ctrl_weak = cx.weak_entity();
        let review_comments: Vec<ReviewAnnotationData> = comments
            .iter()
            .filter_map(|comment| {
                let line = comment.start_line? as usize;
                let end_line = comment
                    .end_line
                    .map(|end| end as usize)
                    .unwrap_or(line)
                    .max(line);
                let side = match comment.side.as_deref() {
                    Some("original") => DiffSide::Original,
                    _ => DiffSide::Modified,
                };
                let excerpt = comment
                    .code_excerpt
                    .clone()
                    .filter(|s| !s.is_empty())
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
                Some(ReviewAnnotationData {
                    id: comment.id.clone(),
                    path: comment.path.clone(),
                    side,
                    line,
                    end_line,
                    resolved: comment.resolved,
                    body: comment.body.clone(),
                    original_lines: lines_from_excerpt(excerpt),
                })
            })
            .collect();

        let composer = self
            .active_popover
            .as_ref()
            .filter(|active| active.mode == DiffPopoverMode::Compose)
            .and_then(|active| {
                let comment_input = self.comment_input.clone()?;
                let pending = self.pending.as_ref()?;
                let target_label = if pending.start_line.is_some() {
                    githunk_core::format_optional_line_range_label(
                        pending.start_line,
                        pending.end_line,
                    )
                } else {
                    rust_i18n::t!("runtime.comment_file_level").into_owned()
                };
                let pending_range = pending.start_line.map(|start| {
                    let side = match pending.side.as_deref() {
                        Some("original") => DiffSide::Original,
                        _ => DiffSide::Modified,
                    };
                    let end = pending.end_line.unwrap_or(start).max(start);
                    DiffLineRange::new(
                        pending.path.clone(),
                        side,
                        start.max(1) as usize,
                        end.max(1) as usize,
                    )
                });
                let editing_comment_id = self.editing_comment_id.clone();
                let editing_comment = editing_comment_id
                    .as_deref()
                    .and_then(|id| comments.iter().find(|c| c.id == id));
                let resolved = editing_comment.is_some_and(|c| c.resolved);
                let excerpt = editing_comment
                    .and_then(|c| c.code_excerpt.clone())
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        self.diff_host.as_ref().and_then(|host| {
                            host.capture_active_diff_excerpt(
                                &pending.path,
                                pending.side.as_deref(),
                                pending.start_line,
                                pending.end_line,
                                cx,
                            )
                        })
                    });
                let original_lines = lines_from_excerpt(excerpt);
                let anchor = &active.anchor;
                let mut seen_ids = std::collections::HashSet::new();
                let sibling_comments: Vec<ReviewAnnotationData> = review_comments
                    .iter()
                    .filter(|ann| {
                        !ann.id.starts_with("plugin:")
                            && ann.path == anchor.path()
                            && ann.side == anchor.side()
                            && anchor.line() >= ann.line.min(ann.end_line).max(1)
                            && anchor.line() <= ann.line.max(ann.end_line).max(1)
                            && seen_ids.insert(ann.id.clone())
                    })
                    .cloned()
                    .collect();
                Some(ReviewPopoverComposerData {
                    target_label: format!("{} · {target_label}", pending.path),
                    comment_input,
                    is_editing: editing_comment_id.is_some(),
                    editing_comment_id,
                    resolved,
                    sibling_comments,
                    pending_range,
                    original_lines,
                })
            });

        let pending_range = composer.as_ref().and_then(|c| c.pending_range.clone());
        let pending_accent = composer.as_ref().map(|c| {
            if c.resolved {
                colors.muted_foreground
            } else {
                colors.primary
            }
        });
        let editing_annotation_id = composer.as_ref().and_then(|c| c.editing_comment_id.clone());
        let can_apply_suggestion = self.active_popover.as_ref().is_some_and(|active| {
            self.diff_host
                .as_ref()
                .is_some_and(|h| h.can_edit_working_tree_file(active.anchor.path(), cx))
        });

        let overlay_ctx = Rc::new(ReviewOverlayContext {
            review_comments,
            composer,
            can_apply_suggestion,
            on_toggle_popover: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |pos, open, window, cx| {
                    ctrl.update(cx, |this, cx| {
                        this.toggle_gutter_popover(pos, open, window, cx);
                    })
                    .ok();
                }
            }),
            on_begin_line_comment: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |pos, window, cx| {
                    let side = match pos.side() {
                        DiffSide::Original => "original",
                        DiffSide::Modified => "modified",
                    };
                    let line = pos.line() as u32;
                    let selection = CommentSelection {
                        path: pos.path().to_string(),
                        side: Some(side.to_string()),
                        start_line: Some(line),
                        end_line: Some(line),
                    };
                    ctrl.update(cx, |this, cx| this.begin_comment(selection, window, cx))
                        .ok();
                }
            }),
            on_copy: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |id, _window, cx| {
                    ctrl.update(cx, |this, cx| this.copy_comment_markdown(id, cx))
                        .ok();
                }
            }),
            on_edit: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |id, window, cx| {
                    ctrl.update(cx, |this, cx| this.begin_edit_comment(id, window, cx))
                        .ok();
                }
            }),
            on_toggle_resolved: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |id, _window, cx| {
                    ctrl.update(cx, |this, cx| this.toggle_comment_resolved(id, cx))
                        .ok();
                }
            }),
            on_delete: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |id, _window, cx| {
                    ctrl.update(cx, |this, cx| this.delete_comment(id, cx)).ok();
                }
            }),
            on_apply_suggestion: can_apply_suggestion.then(|| {
                let ctrl = ctrl_weak.clone();
                Rc::new(
                    move |comment_id: String,
                          replacement: String,
                          window: &mut Window,
                          cx: &mut gpui_kit::App| {
                        ctrl.update(cx, |this, cx| {
                            this.apply_comment_suggestion(comment_id, replacement, window, cx);
                        })
                        .ok();
                    },
                ) as ApplySuggestionCallback
            }),
            on_save_comment: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |window, cx| {
                    ctrl.update(cx, |this, cx| this.save_comment(window, cx))
                        .ok();
                }
            }),
            on_cancel_comment: Rc::new({
                let ctrl = ctrl_weak;
                move |_window, cx| {
                    ctrl.update(cx, |this, cx| this.cancel_comment(cx)).ok();
                }
            }),
        });

        let decorations = crate::diff_overlay::build_diff_decorations(
            &overlay_ctx.review_comments,
            self.active_popover.as_ref(),
            pending_range.as_ref(),
            pending_accent,
            editing_annotation_id.as_deref(),
            colors,
        );
        let (marker_positions, groups) = crate::diff_overlay::build_diff_gutter_markers(
            &overlay_ctx.review_comments,
            self.annotations_visible,
            self.active_popover.as_ref(),
        );
        let groups_rc = Rc::new(groups);
        let active_popover = self.active_popover.clone();
        let active_popover_for_inline = self.active_popover.clone();
        let overlay_ctx_for_inline = Rc::clone(&overlay_ctx);
        let groups_for_inline = Rc::clone(&groups_rc);
        let render_gutter_marker: GutterMarkerRenderFn = Rc::new(move |pos, row_height, cx| {
            let comments = groups_rc.get(pos)?;
            Some(crate::diff_overlay::render_review_gutter_popover(
                pos,
                comments,
                active_popover.as_ref(),
                &overlay_ctx,
                row_height,
                cx,
            ))
        });

        let ctrl_gutter_add = cx.weak_entity();
        let mut layer =
            DiffOverlayLayer::new_markers(marker_positions, decorations, render_gutter_marker)
                .with_gutter_add_comment(Rc::new(move |range, window, cx| {
                    let side = match range.end_side() {
                        DiffSide::Original => "original",
                        DiffSide::Modified => "modified",
                    };
                    let start = range.start_line().min(range.end_line()) as u32;
                    let end = range.start_line().max(range.end_line()) as u32;
                    let selection = CommentSelection {
                        path: range.path().to_owned(),
                        side: Some(side.to_owned()),
                        start_line: Some(start),
                        end_line: Some(end),
                    };
                    ctrl_gutter_add
                        .update(cx, |this, cx| this.begin_comment(selection, window, cx))
                        .ok();
                }));
        if let Some(active) = active_popover_for_inline {
            let card_line = if active.mode == DiffPopoverMode::View {
                groups_for_inline
                    .get(&active.anchor)
                    .and_then(|items| items.iter().map(|c| c.line.max(c.end_line)).max())
                    .unwrap_or_else(|| active.anchor.line())
            } else {
                active.anchor.line()
            };
            let card_pos = githunk_plugin_api::DiffLinePosition::new(
                active.anchor.path(),
                active.anchor.side(),
                card_line,
            );
            let side_tag = card_pos.side().as_str();
            let anchor_id = format!(
                "review-card:{}:{side_tag}:{}",
                card_pos.path(),
                card_pos.line()
            );
            let slot_anchor = DiffInlineSlotAnchor::line(anchor_id, card_pos.clone());
            let comments = groups_for_inline
                .get(&active.anchor)
                .cloned()
                .unwrap_or_default();
            let card_view = self
                .inline_card_view
                .get_or_insert_with(|| cx.new(crate::diff_overlay::ReviewInlineCardView::new))
                .clone();
            let comment_input = (active.mode == DiffPopoverMode::Compose)
                .then(|| self.comment_input.clone())
                .flatten();
            let card_state = crate::diff_overlay::ReviewInlineCardState {
                pos: active.anchor.clone(),
                comments,
                mode: active.mode,
                overlay_ctx: overlay_ctx_for_inline,
            };
            card_view.update(cx, |view, cx| view.sync(card_state, comment_input, cx));
            if std::mem::take(&mut self.pending_focus_inline_card)
                && active.mode == DiffPopoverMode::View
            {
                card_view.read(cx).focus_handle().clone().focus(window, cx);
            }
            let renderer: InlineWidgetRenderFn = Rc::new(move |anchor, _window, _cx| {
                let pos = anchor.position()?;
                if pos != &card_pos {
                    return None;
                }
                Some(div().w_full().child(card_view.clone()).into_any_element())
            });
            layer = layer.with_inline_widgets(vec![slot_anchor], renderer);
        } else {
            self.pending_focus_inline_card = false;
            if let Some(card) = self.inline_card_view.clone() {
                card.update(cx, |view, cx| view.clear(cx));
            }
        }

        Some(layer)
    }

    pub fn render_inspector_pane_parts(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, AnyElement)> {
        self.sync_summary(window, cx);
        let window_id = window.window_handle().window_id();
        let state = self.panel_state(window_id, cx)?;
        let ctrl_weak = cx.weak_entity();
        let props = ReviewBarProps {
            collapsed: state.panel_collapsed,
            verdict: state.verdict,
            summary_input: state.summary_input,
            total_comments: state.total_comments,
            unresolved_comments: state.unresolved_comments,
            can_advance_bookmark: state.can_advance_bookmark,
            bookmark_advance: state.bookmark_advance,
            bookmark_label: state.bookmark_label,
            context_label: state.context_label,
            has_content: state.has_content,
            finish_tab_active: state.finish_popover_open,
            comment_filter: state.comment_filter,
            annotations_visible: state.annotations_visible,
            comments: state.comments,
        };
        let callbacks = ReviewBarCallbacks {
            on_toggle_collapsed: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |cx| {
                    ctrl.update(cx, |this, cx| {
                        this.toggle_panel_collapsed_for_window(Some(window_id), cx)
                    })
                    .ok();
                }
            }),
            on_set_finish_tab: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |open, cx| {
                    ctrl.update(cx, |this, cx| {
                        this.set_finish_popover_open(window_id, open, cx)
                    })
                    .ok();
                }
            }),
            on_set_filter: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |filter, cx| {
                    ctrl.update(cx, |this, cx| {
                        this.set_comment_filter_for_window(Some(window_id), filter, cx)
                    })
                    .ok();
                }
            }),
            on_set_verdict: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |verdict, cx| {
                    ctrl.update(cx, |this, cx| this.set_verdict(verdict, cx))
                        .ok();
                }
            }),
            on_jump_comment: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |id, window, cx| {
                    ctrl.update(cx, |this, cx| this.jump_to_comment(id, window, cx))
                        .ok();
                }
            }),
            on_copy_comment: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |id, cx| {
                    ctrl.update(cx, |this, cx| this.copy_comment_markdown(id, cx))
                        .ok();
                }
            }),
            on_edit_comment: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |id, window, cx| {
                    ctrl.update(cx, |this, cx| this.begin_edit_comment(id, window, cx))
                        .ok();
                }
            }),
            on_toggle_resolved: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |id, cx| {
                    ctrl.update(cx, |this, cx| this.toggle_comment_resolved(id, cx))
                        .ok();
                }
            }),
            on_delete_comment: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |id, cx| {
                    ctrl.update(cx, |this, cx| this.delete_comment(id, cx)).ok();
                }
            }),
            on_toggle_bookmark: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |cx| {
                    ctrl.update(cx, |this, cx| this.toggle_bookmark_advance(cx))
                        .ok();
                }
            }),
            on_preview_markdown: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |window, cx| {
                    ctrl.update(cx, |this, cx| this.preview_review_markdown(window, cx))
                        .ok();
                }
            }),
            on_copy: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |cx| {
                    ctrl.update(cx, |this, cx| this.copy_review_markdown(cx))
                        .ok();
                }
            }),
            on_export_markdown: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |cx| {
                    ctrl.update(cx, |this, cx| this.export_review_markdown_file(cx))
                        .ok();
                }
            }),
            on_export_multi_repo: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |window, cx| {
                    ctrl.update(cx, |this, cx| {
                        let ws_id = this
                            .diff_host
                            .as_ref()
                            .and_then(|host| host.active_workspace_info(cx))
                            .map(|(id, _)| id);
                        this.open_multi_repo_export_dialog(ws_id, window, cx);
                    })
                    .ok();
                }
            }),
            on_save: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |window, cx| {
                    ctrl.update(cx, |this, cx| this.save_review(window, cx))
                        .ok();
                }
            }),
            on_clear_draft: Rc::new({
                let ctrl = ctrl_weak.clone();
                move |window, cx| {
                    ctrl.update(cx, |this, cx| this.clear_active_draft(window, cx))
                        .ok();
                }
            }),
            on_toggle_annotations_visible: Rc::new({
                let ctrl = ctrl_weak;
                move |cx| {
                    ctrl.update(cx, |this, cx| this.toggle_annotations_visible(cx))
                        .ok();
                }
            }),
        };
        let renderer = crate::inspector::PluginReviewInspectorRenderer;
        Some(renderer.render_pane_parts(props, callbacks, window, cx))
    }
}

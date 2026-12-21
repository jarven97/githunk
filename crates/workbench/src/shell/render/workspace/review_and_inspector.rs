use super::*;

impl AppShell {
    pub(crate) fn diff_center_redraw_callback(&self) -> std::rc::Rc<dyn Fn(&mut App)> {
        let view = self.file_tree_diff.diff_center_view.downgrade();
        std::rc::Rc::new(move |cx: &mut App| {
            let view = view.clone();
            cx.defer(move |cx| {
                view.update(cx, |_, cx| cx.notify()).ok();
            });
        })
    }

    pub(crate) fn review_diff_layer(&self, cx: &mut Context<Self>) -> Option<ui::ReviewDiffLayer> {
        let renderer = self
            .plugins
            .services()
            .get::<githunk_plugin_review_api::ReviewDiffOverlayRendererKey>()?;
        let context = self.review_context(cx)?;
        let comments = self
            .review
            .drafts
            .get(&context.key)
            .map(|draft| draft.comments.clone())
            .unwrap_or_default();
        let app_weak = cx.weak_entity();
        let mut annotations: Vec<ui::ReviewAnnotationData> = comments
            .iter()
            .flat_map(|comment| {
                comment.all_snippets().into_iter().filter_map(|snippet| {
                    let line = snippet.start_line? as usize;
                    let end_line = snippet
                        .end_line
                        .map(|end| end as usize)
                        .unwrap_or(line)
                        .max(line);
                    let side = match snippet.side.as_deref() {
                        Some("original") => DiffSide::Original,
                        _ => DiffSide::Modified,
                    };
                    Some(ui::ReviewAnnotationData {
                        id: comment.id.clone(),
                        path: snippet.path,
                        side,
                        line,
                        end_line,
                        severity: comment.severity,
                        category: comment.category,
                        resolved: comment.resolved,
                        body: comment.body.clone(),
                    })
                })
            })
            .collect();
        if let Some(active_path) = self.active_code_file_path(cx) {
            for plugin_ann in self.collect_diff_gutter_annotations(Path::new(&active_path), cx) {
                let line = plugin_ann.line.max(1) as usize;
                let end_line = plugin_ann
                    .end_line
                    .map(|end| end.max(1) as usize)
                    .unwrap_or(line)
                    .max(line);
                let side = match plugin_ann.side {
                    Some(crate::plugin::DiffLineSide::Original) => DiffSide::Original,
                    _ => DiffSide::Modified,
                };
                let severity = match plugin_ann.severity {
                    crate::plugin::DiffAnnotationSeverity::Error => {
                        githunk_plugin_review_api::ReviewSeverity::Blocker
                    }
                    crate::plugin::DiffAnnotationSeverity::Warning => {
                        githunk_plugin_review_api::ReviewSeverity::Suggestion
                    }
                    crate::plugin::DiffAnnotationSeverity::Info
                    | crate::plugin::DiffAnnotationSeverity::Hint => {
                        githunk_plugin_review_api::ReviewSeverity::Note
                    }
                };
                let body = if plugin_ann.badge.is_empty() {
                    plugin_ann.tooltip.clone()
                } else {
                    format!("[{}] {}", plugin_ann.badge, plugin_ann.tooltip)
                };
                annotations.push(ui::ReviewAnnotationData {
                    id: format!(
                        "plugin:{}:{}:{}",
                        plugin_ann.plugin_id, plugin_ann.file_path, line
                    ),
                    path: plugin_ann.file_path,
                    side,
                    line,
                    end_line,
                    severity,
                    category: githunk_plugin_review_api::ReviewCategory::General,
                    resolved: false,
                    body,
                });
            }
        }
        let format_chip_label = |path: &str, start: usize, end: usize| -> String {
            let short_file = Path::new(path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(path);
            let range = if end > start {
                format!("L{start}–L{end}")
            } else {
                format!("L{start}")
            };
            format!("{short_file}:{range}")
        };
        let composer = self
            .review
            .active_popover
            .as_ref()
            .filter(|active| active.mode == review::ReviewPopoverMode::Compose)
            .and_then(|active| {
                let comment_input = self.review.comment_input.clone()?;
                let pending = self.review.pending.as_ref()?;
                let target_label = match (pending.start_line, pending.end_line) {
                    (Some(start), Some(end)) if end > start => format!("L{start}–L{end}"),
                    (Some(start), _) => format!("L{start}"),
                    _ => crate::t!("review.comment_file_level").to_string(),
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
                let editing_comment_id = self.review.editing_comment_id.clone();
                let editing_comment = editing_comment_id
                    .as_deref()
                    .and_then(|id| comments.iter().find(|c| c.id == id));
                let resolved = editing_comment.is_some_and(|c| c.resolved);
                let snippets: Vec<ui::ReviewSnippetChipData> = if let Some(existing) = editing_comment
                {
                    existing
                        .all_snippets()
                        .into_iter()
                        .enumerate()
                        .map(|(ix, s)| {
                            let start = s.start_line.unwrap_or(1).max(1) as usize;
                            let end = s.end_line.unwrap_or(start as u32).max(start as u32) as usize;
                            let side = match s.side.as_deref() {
                                Some("original") => DiffSide::Original,
                                _ => DiffSide::Modified,
                            };
                            let label = format_chip_label(&s.path, start, end);
                            ui::ReviewSnippetChipData {
                                path: s.path,
                                side,
                                start_line: start,
                                end_line: end,
                                label,
                                is_primary: ix == 0,
                            }
                        })
                        .collect()
                } else {
                    let mut list = Vec::with_capacity(1 + self.review.pending_extra_snippets.len());
                    let start = pending.start_line.unwrap_or(1).max(1) as usize;
                    let end = pending.end_line.unwrap_or(start as u32).max(start as u32) as usize;
                    let side = match pending.side.as_deref() {
                        Some("original") => DiffSide::Original,
                        _ => DiffSide::Modified,
                    };
                    list.push(ui::ReviewSnippetChipData {
                        path: pending.path.clone(),
                        side,
                        start_line: start,
                        end_line: end,
                        label: format_chip_label(&pending.path, start, end),
                        is_primary: true,
                    });
                    for s in &self.review.pending_extra_snippets {
                        let s_start = s.start_line.unwrap_or(1).max(1) as usize;
                        let s_end =
                            s.end_line.unwrap_or(s_start as u32).max(s_start as u32) as usize;
                        let s_side = match s.side.as_deref() {
                            Some("original") => DiffSide::Original,
                            _ => DiffSide::Modified,
                        };
                        list.push(ui::ReviewSnippetChipData {
                            path: s.path.clone(),
                            side: s_side,
                            start_line: s_start,
                            end_line: s_end,
                            label: format_chip_label(&s.path, s_start, s_end),
                            is_primary: false,
                        });
                    }
                    list
                };
                let anchor = &active.anchor;
                let mut seen_ids = std::collections::HashSet::new();
                let sibling_comments: Vec<ui::ReviewAnnotationData> = annotations
                    .iter()
                    .filter(|ann| {
                        !ann.id.starts_with("plugin:")
                            && ann.path == anchor.path().as_str()
                            && ann.side == anchor.side()
                            && anchor.line() >= ann.line.min(ann.end_line).max(1)
                            && anchor.line() <= ann.line.max(ann.end_line).max(1)
                            && seen_ids.insert(ann.id.clone())
                    })
                    .cloned()
                    .collect();
                Some(ui::ReviewPopoverComposerData {
                    target_label: format!("{} · {target_label}", pending.path),
                    comment_input,
                    severity: self.review.pending_severity,
                    category: self.review.pending_category,
                    is_editing: editing_comment_id.is_some(),
                    editing_comment_id,
                    resolved,
                    sibling_comments,
                    snippets,
                    pending_range,
                })
            });
        let on_toggle_popover: ui::ToggleReviewPopoverCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |pos, open, window, cx| {
                app.update(cx, |app, cx| {
                    app.toggle_review_gutter_popover(pos, open, window, cx);
                })
                .ok();
            }
        });
        let on_begin_line_comment: ui::BeginLineCommentCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |pos, window, cx| {
                let side = match pos.side() {
                    DiffSide::Original => "original",
                    DiffSide::Modified => "modified",
                };
                let line = pos.line() as u32;
                let selection = crate::shell::review::CommentSelection {
                    path: pos.path().to_string(),
                    side: Some(side.to_string()),
                    start_line: Some(line),
                    end_line: Some(line),
                };
                app.update(cx, |app, cx| {
                    app.begin_review_comment(selection, window, cx)
                })
                .ok();
            }
        });
        let on_edit: ui::EditAnnotationCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, window, cx| {
                app.update(cx, |app, cx| app.begin_edit_review_comment(id, window, cx))
                    .ok();
            }
        });
        let on_toggle_resolved: ui::ToggleResolvedAnnotationCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, _window, cx| {
                app.update(cx, |app, cx| app.toggle_review_comment_resolved(id, cx))
                    .ok();
            }
        });
        let on_copy: ui::CopyAnnotationCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, _window, cx| {
                app.update(cx, |app, cx| app.copy_review_comment_markdown(id, cx))
                    .ok();
            }
        });
        let on_delete: ui::DeleteAnnotationCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, _window, cx| {
                app.update(cx, |app, cx| app.delete_review_comment(id, cx))
                    .ok();
            }
        });
        let on_set_severity: ui::SetReviewSeverityCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |severity, _window, cx| {
                app.update(cx, |app, cx| app.set_pending_severity(severity, cx))
                    .ok();
            }
        });
        let on_set_category: ui::SetReviewCategoryCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |category, _window, cx| {
                app.update(cx, |app, cx| app.set_pending_category(category, cx))
                    .ok();
            }
        });
        let on_save_comment: ui::SaveReviewCommentCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |window, cx| {
                app.update(cx, |app, cx| app.save_review_comment(window, cx))
                    .ok();
            }
        });
        let on_cancel_comment: ui::CancelReviewCommentCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |_window, cx| {
                app.update(cx, |app, cx| app.cancel_review_comment(cx)).ok();
            }
        });
        let on_start_append_snippet: ui::StartAppendSnippetCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |_window, cx| {
                app.update(cx, |app, cx| app.start_append_review_snippet(cx))
                    .ok();
            }
        });
        let on_remove_snippet: ui::RemoveSnippetCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |index, _window, cx| {
                app.update(cx, |app, cx| app.remove_review_snippet(index, cx))
                    .ok();
            }
        });
        let on_jump_snippet: ui::JumpSnippetCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |path, side, start_line, window, cx| {
                app.update(cx, |app, cx| {
                    app.jump_to_review_snippet(path, side, start_line, window, cx);
                })
                .ok();
            }
        });
        Some(ui::ReviewDiffLayer {
            renderer,
            annotations,
            annotations_visible: self.review.annotations_visible,
            active_popover: self.review.active_popover.clone(),
            composer,
            on_toggle_popover,
            on_begin_line_comment,
            on_copy,
            on_edit,
            on_toggle_resolved,
            on_delete,
            on_set_severity,
            on_set_category,
            on_save_comment,
            on_cancel_comment,
            on_start_append_snippet,
            on_remove_snippet,
            on_jump_snippet,
        })
    }

    pub(crate) fn render_review_bar_pane_parts(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, AnyElement)> {
        let renderer = self
            .plugins
            .services()
            .get::<githunk_plugin_review_api::ReviewInspectorRendererKey>()?;
        let state = self.review_panel_state(cx)?;
        let app_weak = cx.weak_entity();
        let on_set_finish_tab: githunk_plugin_review_api::ReviewBoolCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |open, cx| {
                app.update(cx, |app, cx| app.set_finish_popover_open(open, cx))
                    .ok();
            }
        });
        let on_set_filter: githunk_plugin_review_api::ReviewFilterCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |filter, cx| {
                app.update(cx, |app, cx| app.set_comment_filter(filter, cx))
                    .ok();
            }
        });
        let on_set_verdict: githunk_plugin_review_api::ReviewVerdictCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |verdict, cx| {
                app.update(cx, |app, cx| app.set_review_verdict(verdict, cx))
                    .ok();
            }
        });
        let on_jump_comment: githunk_plugin_review_api::ReviewStringWindowCallback =
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |id, window, cx| {
                    app.update(cx, |app, cx| app.jump_to_review_comment(id, window, cx))
                        .ok();
                }
            });
        let on_copy_comment: githunk_plugin_review_api::ReviewStringCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, cx| {
                app.update(cx, |app, cx| app.copy_review_comment_markdown(id, cx))
                    .ok();
            }
        });
        let on_edit_comment: githunk_plugin_review_api::ReviewStringWindowCallback =
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |id, window, cx| {
                    app.update(cx, |app, cx| app.begin_edit_review_comment(id, window, cx))
                        .ok();
                }
            });
        let on_toggle_resolved: githunk_plugin_review_api::ReviewStringCallback =
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |id, cx| {
                    app.update(cx, |app, cx| app.toggle_review_comment_resolved(id, cx))
                        .ok();
                }
            });
        let on_delete_comment: githunk_plugin_review_api::ReviewStringCallback =
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |id, cx| {
                    app.update(cx, |app, cx| app.delete_review_comment(id, cx))
                        .ok();
                }
            });
        let on_toggle_bookmark: githunk_plugin_review_api::ReviewActionCallback =
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| app.toggle_bookmark_advance(cx))
                        .ok();
                }
            });
        let on_preview_markdown: githunk_plugin_review_api::ReviewWindowActionCallback =
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |window, cx| {
                    app.update(cx, |app, cx| app.preview_review_markdown(window, cx))
                        .ok();
                }
            });
        let on_copy: githunk_plugin_review_api::ReviewActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |cx| {
                app.update(cx, |app, cx| app.copy_review_markdown(cx)).ok();
            }
        });
        let on_export_markdown: githunk_plugin_review_api::ReviewActionCallback =
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| app.export_review_markdown_file(cx))
                        .ok();
                }
            });
        let on_export_multi_repo: githunk_plugin_review_api::ReviewWindowActionCallback =
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |window, cx| {
                    let ws_id = app
                        .update(cx, |app, cx| {
                            let active_ws = app.active_tab().and_then(|tab| {
                                let t = tab.read(cx);
                                app.tab_state
                                    .workspaces
                                    .workspace_for_repo_id(&t.session_id)
                                    .or_else(|| {
                                        let path = app.persisted_tab_path_for(t);
                                        app.tab_state.workspaces.workspace_for_repo(&path)
                                    })
                                    .map(|ws| ws.id.clone())
                            });
                            app.open_multi_repo_review_export_dialog(active_ws, window, cx);
                        })
                        .ok();
                    let _ = ws_id;
                }
            });
        let on_save: githunk_plugin_review_api::ReviewWindowActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |window, cx| {
                app.update(cx, |app, cx| app.save_review(window, cx)).ok();
            }
        });
        let on_toggle_collapsed: githunk_plugin_review_api::ReviewActionCallback =
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| app.toggle_review_panel_collapsed(cx))
                        .ok();
                }
            });
        let on_toggle_annotations_visible: githunk_plugin_review_api::ReviewActionCallback =
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| app.toggle_annotations_visible(cx))
                        .ok();
                }
            });
        let props = githunk_plugin_review_api::ReviewBarProps {
            collapsed: self.review_panel_collapsed,
            verdict: state.verdict,
            summary_input: state.summary_input,
            blockers: state.blockers,
            majors: state.majors,
            suggestions: state.suggestions,
            notes: state.notes,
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
        Some(renderer.render_pane_parts(
            props,
            githunk_plugin_review_api::ReviewBarCallbacks {
                on_toggle_collapsed,
                on_set_finish_tab,
                on_set_filter,
                on_set_verdict,
                on_jump_comment,
                on_copy_comment,
                on_edit_comment,
                on_toggle_resolved,
                on_delete_comment,
                on_toggle_bookmark,
                on_preview_markdown,
                on_copy,
                on_export_markdown,
                on_export_multi_repo,
                on_save,
                on_toggle_annotations_visible,
            },
            cx,
        ))
    }

    pub(crate) fn render_working_tree_inspector(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let merge_banner = self.render_merge_status_banner(cx);
        let tab_ref = tab.read(cx);
        let id = tab_ref.id;
        let changes = tab_ref.changes();
        let busy = tab_ref.busy.is_some();
        let active_op = tab_ref.active_toolbar_op;
        let working_tree_loading = tab_ref.is_working_tree_loading();
        let can_commit = tab_ref.is_committable();
        let no_verify = tab_ref.no_verify();
        let amend = tab_ref.amend();
        let can_amend = tab_ref.is_amendable();
        let push_after_commit = tab_ref.push_after_commit();
        let index = Arc::clone(&self.file_tree_diff.changed_files_index);
        let staged = index.staged_count;
        let submodules = tab_ref
            .snapshot
            .as_ref()
            .map(|s| s.submodules.as_slice())
            .unwrap_or(&[]);
        let in_conflict = tab_ref.merge_head().is_some()
            || tab_ref
                .snapshot
                .as_ref()
                .is_some_and(|s| s.rebase_in_progress)
            || changes.iter().any(|c| c.is_conflict());
        let app_weak = cx.weak_entity();
        let props = ui::FileTreeProps {
            changes,
            submodules,
            in_conflict,
            index,
            busy,
            staging_all: active_op == Some(state::ActiveToolbarOperation::StageAll),
            unstaging_all: active_op == Some(state::ActiveToolbarOperation::UnstageAll),
            discarding_all: active_op == Some(state::ActiveToolbarOperation::DiscardAll),
            working_tree_loading,
            tree: Some(self.file_tree_diff.file_tree.clone()),
            view: self.file_tree_diff.file_tree_view,
            expanded_tree_items: &self.file_tree_diff.expanded_tree_items,
        };
        let callbacks = self.host_adapter.file_tree_callbacks();

        let toolbar = ui::render_changed_files_toolbar(&props, &callbacks, cx);

        let unstaged_expanded = !self.file_tree_diff.wt_unstaged_collapsed;
        let staged_expanded = !self.file_tree_diff.wt_staged_collapsed;
        let commit_expanded = !self.commit_box_collapsed;

        let unstaged_header = ui::render_change_section_header(
            ui::ChangeSection::Unstaged,
            unstaged_expanded,
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.wt_unstaged_collapsed =
                            !app.file_tree_diff.wt_unstaged_collapsed;
                        cx.notify();
                    })
                    .ok();
                }
            }),
            &props,
            &callbacks,
            cx,
        );

        let staged_header = ui::render_change_section_header(
            ui::ChangeSection::Staged,
            staged_expanded,
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.wt_staged_collapsed =
                            !app.file_tree_diff.wt_staged_collapsed;
                        cx.notify();
                    })
                    .ok();
                }
            }),
            &props,
            &callbacks,
            cx,
        );

        let unstaged_view = self.file_tree_diff.unstaged_section_view.clone();
        let staged_view = self.file_tree_diff.staged_section_view.clone();
        let unstaged_body = div().size_full().child(unstaged_view).into_any_element();
        let staged_body = div().size_full().child(staged_view).into_any_element();

        let merge_in_progress = tab.read(cx).merge_head().is_some();
        let commit_summary_input = self.search_inputs.commit_summary_input.clone();
        let commit_summary_counter = self.search_inputs.commit_summary_counter_view.clone();
        let commit_input = self.search_inputs.commit_input.clone();
        let (commit_header, commit_body) = ui::commit_box::render_pane_parts(
            ui::CommitBoxProps {
                tab_id: id,
                commit_summary_input: &commit_summary_input,
                commit_summary_counter: &commit_summary_counter,
                commit_input: &commit_input,
                can_commit,
                no_verify,
                can_no_verify: true,
                amend,
                can_amend,
                push_after_commit,
                can_push_after_commit: true,
                staged,
                busy,
                committing: active_op == Some(state::ActiveToolbarOperation::Commit),
                aborting_merge: active_op == Some(state::ActiveToolbarOperation::AbortMerge),
                collapsed: !commit_expanded,
                merge_in_progress,
            },
            self.host_adapter.commit_box_callbacks(id),
            cx,
        );

        let panes = vec![
            ui::AccordionPane {
                id: "wt-unstaged",
                header: unstaged_header,
                body: Some(unstaged_body),
                expanded: unstaged_expanded,
                min_height: 80.0,
                max_height: None,
            },
            ui::AccordionPane {
                id: "wt-staged",
                header: staged_header,
                body: Some(staged_body),
                expanded: staged_expanded,
                min_height: 80.0,
                max_height: None,
            },
            ui::AccordionPane {
                id: "wt-commit",
                header: commit_header,
                body: Some(commit_body),
                expanded: commit_expanded,
                min_height: 220.0,
                max_height: None,
            },
        ];

        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(toolbar)
            .children(merge_banner)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(ui::render_accordion_pane_stack(
                        "working-tree-pane-stack",
                        self.file_tree_diff.wt_pane_stack.clone(),
                        panes,
                        cx,
                    )),
            )
            .into_any_element()
    }
}

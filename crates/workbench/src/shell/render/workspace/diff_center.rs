use super::*;

impl AppShell {
    pub fn render_diff_center_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let _diff_host_lease = self.lease_diff_host(cx);
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        if tab.read(cx).center_view() == CenterView::FilePreview {
            return self.render_file_preview_center_body(window, cx);
        }
        let target = tab.read(cx).active_diff_target();
        let selected_path = target.as_ref().map(|target| target.path().to_path_buf());
        let error = tab.read(cx).error.clone();
        let is_working_tree = matches!(target, Some(ActiveDiff::WorkingTree { .. }));
        let change = match target.as_ref() {
            Some(ActiveDiff::WorkingTree { .. }) => tab.read(cx).selected_change().cloned(),
            _ => None,
        };
        let (_tab_id, active_diff, submodule_exists, busy, active_op) = {
            let tab_ref = tab.read(cx);
            let active_diff = match target.as_ref() {
                Some(ActiveDiff::Comparison { .. }) => tab_ref.comparison_diff().cloned(),
                _ => tab_ref.diff().cloned(),
            };
            let submodule_exists = active_diff
                .as_ref()
                .and_then(|diff| diff.submodule.as_ref().map(|_| diff.path.as_path()))
                .is_some_and(|sub_path| {
                    tab_ref
                        .snapshot
                        .as_ref()
                        .is_some_and(|s| s.submodules.iter().any(|p| p == sub_path))
                        && AppShell::resolve_submodule_entry_path(
                            self.host.as_ref(),
                            &tab_ref.origin,
                            &tab_ref.active_worktree,
                            sub_path,
                        )
                        .is_some()
                });
            let busy = tab_ref.busy.is_some();
            let active_op = tab_ref.active_toolbar_op;
            (tab_ref.id, active_diff, submodule_exists, busy, active_op)
        };
        let (can_toggle_multi_file, multi_file_count) = self.active_multi_file_toggle_info(cx);
        let multi_override = self.peek_active_multi_file_diff(cx);
        let is_multi_file = multi_override.is_some();
        let (added, removed, diff_state, multi_override_diff) =
            if let Some((multi_state, multi_diff)) = multi_override {
                let stats = multi_diff
                    .as_ref()
                    .map(|diff| (diff.added, diff.removed))
                    .unwrap_or((0, 0));
                (stats.0, stats.1, multi_state, multi_diff)
            } else {
                match target.as_ref() {
                    Some(ActiveDiff::Comparison { comparison, path }) => {
                        let stats = active_diff
                            .as_ref()
                            .map(|diff| (diff.added, diff.removed))
                            .unwrap_or((0, 0));
                        (
                            stats.0,
                            stats.1,
                            self.comparison_diff_state(&tab, *comparison, path, cx),
                            None,
                        )
                    }
                    _ => {
                        let stats = active_diff
                            .as_ref()
                            .map(|diff| (diff.added, diff.removed))
                            .unwrap_or((0, 0));
                        (stats.0, stats.1, self.diff_state(&tab, cx), None)
                    }
                }
            };
        let colors = cx.theme().colors;
        let active_patch_arc = multi_override_diff
            .as_deref()
            .or(active_diff.as_ref())
            .map(|d| {
                if !d.full_patch.is_empty() {
                    Arc::clone(&d.full_patch)
                } else {
                    Arc::clone(&d.patch)
                }
            });
        let active_patch = active_patch_arc.as_deref().map(String::as_str);
        let change_is_conflict = change.as_ref().is_some_and(|c| c.is_conflict());
        let is_submodule_diff = active_diff.as_ref().is_some_and(|d| d.submodule.is_some());
        let repo_context = tab.read(cx).snapshot.as_ref().map(|s| s.context.clone());
        let read_service = self.bundle_for_tab(&tab, cx).map(|b| Rc::clone(&b.read));
        let registry = self
            .plugins
            .services()
            .get::<githunk_plugin_api::DiffRendererRegistryServiceKey>()
            .map(|svc| svc.snapshot_registry())
            .unwrap_or_else(|| Arc::new(githunk_diff::DiffRendererRegistry::with_builtins()));
        let render_input = active_diff
            .as_ref()
            .filter(|_| !is_multi_file && !is_submodule_diff)
            .and_then(|diff| {
                crate::shell::diff_trees::build_diff_render_input(
                    diff,
                    read_service.as_ref(),
                    repo_context.as_ref(),
                )
            });
        let (
            custom_renderer_view,
            custom_renderer_label,
            custom_renderer_supports_source_toggle,
            custom_renderer_active,
            custom_renderer_toolbar_extras,
        ) = if let Some(input) = render_input
            && let Some(renderer) = registry.resolve_diff(&input)
        {
            let desc = renderer.descriptor();
            let view = self.file_tree_diff.custom_diff_view.sync_diff(
                renderer.as_ref(),
                input,
                window,
                cx,
            );
            let extras = renderer.render_toolbar_extras(&view, window, cx);
            let active = if desc.supports_source_toggle {
                self.file_tree_diff.diff_markdown_preview
            } else {
                true
            };
            (
                Some(view),
                Some(desc.label),
                desc.supports_source_toggle,
                active,
                extras,
            )
        } else {
            self.file_tree_diff.custom_diff_view.clear();
            (None, None, false, false, Vec::new())
        };
        let is_text_conflict = is_working_tree
            && change_is_conflict
            && !is_submodule_diff
            && !(custom_renderer_view.is_some() && !custom_renderer_supports_source_toggle);
        let remaining_conflicted_files = tab
            .read(cx)
            .changes()
            .iter()
            .filter(|c| c.is_conflict())
            .count();
        let showing_structured_conflict =
            is_text_conflict && self.file_tree_diff.conflict_model.is_some();
        let (span_highlights, decorations, search_overlays, search_open, precomputed_selected) =
            if showing_structured_conflict
                && let Some(model) = self.file_tree_diff.conflict_model.as_ref()
            {
                let conflict_path = selected_path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                self.search_inputs
                    .diff_search
                    .sync_for_conflict_model(&conflict_path, model);
                let (s, d, o, open) = self.build_code_search_overlays(DiffMode::Split, colors, cx);
                (s, d, o, open, None)
            } else {
                let (s, d, o, open, sel) =
                    self.prepare_code_search(&diff_state, active_patch, colors, cx);
                (s, d, o, open, Some(sel))
            };
        let selected_range =
            self.active_code_selection_range_with_selected(precomputed_selected.as_deref(), cx);
        let conflict_result_textarea =
            is_text_conflict.then(|| self.ensure_conflict_result_textarea(window, cx));
        let app_weak = cx.weak_entity();
        let conflict_cursor = self.active_code_cursor(cx).and_then(|pos| {
            let conflict_side = match pos.side() {
                DiffSide::Original => ui::ConflictSide::Current,
                DiffSide::Modified => ui::ConflictSide::Incoming,
            };
            (selected_path
                .as_ref()
                .map(|p| p.display().to_string())
                .as_deref()
                == Some(pos.path()))
            .then_some((conflict_side, pos.line()))
        });
        let conflict_focus_handle = self.file_tree_diff.conflict_focus_handle.clone();
        let conflict_result_search_overlay =
            self.build_editor_search_overlay(EditorSearchTarget::ConflictResult, colors, cx);
        let conflict_inline_blame = if conflict_result_textarea.is_some()
            && let Some(path) = selected_path.clone()
        {
            self.build_conflict_inline_blame_trailing(path, conflict_cursor, cx)
        } else {
            None
        };
        let conflict_layer = conflict_result_textarea.map(|result_textarea| {
            let diff_state_for_nav = diff_state.clone();
            ui::ConflictViewLayer {
                mode: self.file_tree_diff.conflict_view_mode,
                show_base: self.file_tree_diff.conflict_show_base,
                inline_editing: self.file_tree_diff.conflict_inline_editing,
                remaining_conflicted_files,
                model: self.file_tree_diff.conflict_model.clone(),
                result_textarea,
                cursor: conflict_cursor,
                focus_handle: Some(conflict_focus_handle.clone()),
                current_scroll: self.file_tree_diff.conflict_current_scroll.clone(),
                incoming_scroll: self.file_tree_diff.conflict_incoming_scroll.clone(),
                result_search_overlay: conflict_result_search_overlay,
                render_line_trailing: conflict_inline_blame,
                on_set_mode: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |mode, _, cx| {
                        app.update(cx, |app, cx| app.set_conflict_view_mode(mode, cx))
                            .ok();
                    }
                }),
                on_toggle_show_base: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.toggle_conflict_show_base(cx))
                            .ok();
                    }
                }),
                on_toggle_inline_editing: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| app.toggle_conflict_inline_editing(window, cx))
                            .ok();
                    }
                }),
                on_undo: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_undo(window, cx);
                        })
                        .ok();
                    }
                }),
                on_redo: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_redo(window, cx);
                        })
                        .ok();
                    }
                }),
                on_step_unresolved: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |forward, _, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_step_unresolved(&diff_state_for_nav, forward, cx)
                        })
                        .ok();
                    }
                }),
                on_toggle_side: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |hunk_ix, side, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_toggle_hunk_side(hunk_ix, side, window, cx)
                        })
                        .ok();
                    }
                }),
                on_set_choice: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |hunk_ix, choice, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_set_hunk_choice(hunk_ix, choice, window, cx)
                        })
                        .ok();
                    }
                }),
                on_apply_all: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |choice, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_apply_all_choice(choice, window, cx)
                        })
                        .ok();
                    }
                }),
                on_sync_result_from_choices: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_sync_result_from_choices(window, cx)
                        })
                        .ok();
                    }
                }),
                on_click_line: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, line, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_click_line(side, line, window, cx)
                        })
                        .ok();
                    }
                }),
                on_select_word: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, line, byte_offset, word, _, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_select_word(side, line, byte_offset, word, cx)
                        })
                        .ok();
                    }
                }),
                on_line_context_menu: Some(std::rc::Rc::new({
                    let app = app_weak.clone();
                    let diff_state = diff_state.clone();
                    move |side, line, line_text, hunk_index, menu, window, cx| {
                        let Some(app) = app.upgrade() else {
                            return menu;
                        };
                        let Some(snap) = app.update(cx, |app, cx| {
                            app.prepare_conflict_context_menu(
                                super::code_context_menu::ConflictLineMenuTarget {
                                    side,
                                    line_no: line,
                                    line_text,
                                    hunk_index,
                                },
                                window,
                                cx,
                            )
                        }) else {
                            return menu;
                        };
                        AppShell::populate_conflict_context_menu(
                            app.downgrade(),
                            diff_state.clone(),
                            menu,
                            &snap,
                            window,
                            cx,
                        )
                    }
                })),
            }
        });
        let multi_file_loading = self.active_multi_file_loading_progress(cx);
        let has_diff = if is_multi_file {
            !diff_state.read(cx).files().is_empty()
        } else {
            active_diff.is_some()
        };
        ui::render_diff(
            ui::DiffViewerProps {
                selected_path,
                old_path: active_diff.as_ref().and_then(|d| d.old_path.clone()),
                has_diff,
                error,
                is_working_tree,
                has_change: change.is_some(),
                change_is_staged: change.as_ref().is_some_and(|c| c.is_staged()),
                change_is_conflict,
                added,
                removed,
                diff_state,
                busy,
                staging_selected: active_op == Some(state::ActiveToolbarOperation::StageSelected),
                saving_resolved: active_op == Some(state::ActiveToolbarOperation::SaveResolved),
                submodule: active_diff.as_ref().and_then(|d| d.submodule.clone()),
                submodule_exists,
                custom_renderer_view,
                custom_renderer_label,
                custom_renderer_supports_source_toggle,
                custom_renderer_active,
                custom_renderer_toolbar_extras,
                patch: active_diff.as_ref().map(|d| Arc::clone(&d.patch)),
                overview_patch: active_patch_arc,
                active_hunk_index: self.file_tree_diff.active_hunk_index,
                split_ratio: self.file_tree_diff.diff_split_ratio,
                full_context: self.file_tree_diff.diff_full_context,
                multi_file: is_multi_file,
                can_toggle_multi_file,
                multi_file_count,
                multi_file_loading,
                inline_mode: self.file_tree_diff.diff_inline_mode,
                search_open: search_open
                    || (showing_structured_conflict
                        && self.search_inputs.editor_search_open
                        && self.search_inputs.editor_search_target
                            == EditorSearchTarget::ConflictResult),
                span_highlights,
                decorations,
                selected_range,
                search_overlays,
                encoding: active_diff.as_ref().map(|d| d.encoding),
                can_switch_encoding: active_diff.as_ref().is_some_and(|d| d.can_redecode()),
                annotations: {
                    let mut layers = Vec::new();
                    if !is_working_tree
                        && let Some(review_layer) = self.diff_annotation_layer(window, cx)
                    {
                        layers.push(review_layer);
                    }
                    if !is_text_conflict
                        && !self.file_tree_diff.diff_blame_enabled
                        && let Some(trailing) = self.build_diff_inline_blame_trailing(cx)
                    {
                        layers.push(
                            githunk_plugin_api::DiffOverlayLayer::empty()
                                .with_line_trailing(trailing),
                        );
                    }
                    githunk_plugin_api::DiffOverlayLayer::merge(layers)
                },
                blame: Some(self.blame_view_layer(cx)),
                file_history: Some(self.file_history_view_layer(cx)),
                conflict: conflict_layer,
            },
            {
                let pointer = Self::code_pointer_callbacks(
                    app_weak.clone(),
                    Some(std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |menu, window, cx| {
                            let Some(app) = app.upgrade() else {
                                return menu;
                            };
                            let Some(snap) =
                                app.update(cx, |app, cx| app.prepare_diff_context_menu(window, cx))
                            else {
                                return menu;
                            };
                            AppShell::populate_diff_context_menu(
                                app.downgrade(),
                                menu,
                                &snap,
                                window,
                                cx,
                            )
                        }
                    })),
                );
                let mut diff_cb = self.host_adapter.diff_viewer_callbacks(
                    pointer,
                    std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |pos, _, cx| {
                            app.update(cx, |app, _| app.record_diff_text_hover(pos))
                                .ok();
                        }
                    }),
                    std::rc::Rc::new({
                        let app = app_weak;
                        move |pos, window, cx| {
                            app.update(cx, |app, cx| app.record_diff_line_click(pos, window, cx))
                                .ok();
                        }
                    }),
                );
                diff_cb.on_set_encoding = Some(std::rc::Rc::new({
                    let app = cx.weak_entity();
                    move |encoding, _, cx| {
                        app.update(cx, |app, cx| app.set_active_file_encoding(encoding, cx))
                            .ok();
                    }
                }));
                diff_cb.on_request_redraw = Some(self.diff_center_redraw_callback());
                if self.detached_diff_host.is_some() {
                    diff_cb.on_pop_out = None;
                }
                diff_cb
            },
            cx,
        )
        .into_any_element()
    }

    pub(crate) fn render_file_preview_center_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let (path, preview, error, work_dir) = {
            let tab_ref = tab.read(cx);
            (
                tab_ref.file_preview_path().map(Path::to_path_buf),
                tab_ref.file_preview().cloned(),
                tab_ref.error.clone(),
                Some(tab_ref.active_worktree.clone()),
            )
        };
        let registry = self
            .plugins
            .services()
            .get::<githunk_plugin_api::DiffRendererRegistryServiceKey>()
            .map(|svc| svc.snapshot_registry())
            .unwrap_or_else(|| Arc::new(githunk_diff::DiffRendererRegistry::with_builtins()));
        let preview_resource = path.as_deref().zip(preview.as_ref()).and_then(|(p, pr)| {
            crate::shell::diff_trees::build_preview_side_resource(p, pr, work_dir.as_deref())
        });
        let (
            custom_renderer_view,
            custom_renderer_label,
            custom_renderer_supports_source_toggle,
            custom_renderer_active,
        ) = if let Some(resource) = preview_resource
            && let Some(renderer) = registry.resolve_preview(&resource)
        {
            let desc = renderer.descriptor();
            let view = self.file_tree_diff.custom_preview_view.sync_preview(
                renderer.as_ref(),
                resource,
                window,
                cx,
            );
            if view.is_some() {
                let active = if desc.supports_source_toggle {
                    self.file_tree_diff.diff_markdown_preview
                } else {
                    true
                };
                (view, Some(desc.label), desc.supports_source_toggle, active)
            } else {
                self.file_tree_diff.custom_preview_view.clear();
                (None, None, false, false)
            }
        } else {
            self.file_tree_diff.custom_preview_view.clear();
            (None, None, false, false)
        };
        let editor_state = self.file_tree_diff.file_preview_editor.clone();
        let empty_diff_state = self.file_tree_diff.empty_diff_state.clone();
        let colors = cx.theme().colors;
        let showing_text_source = preview.as_ref().is_some_and(|p| {
            matches!(p.content, githunk_core::RepoFilePreviewContent::Text { .. })
                && !(custom_renderer_view.is_some() && custom_renderer_active)
        });
        let blame_enabled = self.file_tree_diff.diff_blame_enabled;
        let (span_highlights, decorations, search_overlays, search_open, precomputed_selected) =
            if showing_text_source && blame_enabled {
                let (s, d, o, open, sel) =
                    self.prepare_code_search(&empty_diff_state, None, colors, cx);
                (s, d, o, open, Some(sel))
            } else if showing_text_source {
                let overlays: Vec<AnyElement> = self
                    .build_editor_search_overlay(EditorSearchTarget::FilePreview, colors, cx)
                    .into_iter()
                    .collect();
                let open = !overlays.is_empty();
                (Vec::new(), Vec::new(), overlays, open, None)
            } else {
                (Vec::new(), Vec::new(), Vec::new(), false, None)
            };
        let selected_range = if showing_text_source {
            if blame_enabled {
                self.active_code_selection_range_with_selected(precomputed_selected.as_deref(), cx)
            } else {
                path.as_ref().and_then(|p| {
                    self.file_preview_selected_line_range(&p.display().to_string(), cx)
                })
            }
        } else {
            None
        };
        let is_editing = self.is_file_preview_editing(cx);
        let custom_renderer_active = custom_renderer_active && !is_editing;
        let can_edit = self.can_edit_active_file_preview(cx)
            && !(custom_renderer_view.is_some() && !custom_renderer_supports_source_toggle);
        let is_dirty = is_editing && self.file_tree_diff.file_preview_dirty;
        let is_saving = is_editing && self.file_tree_diff.file_preview_saving;
        let inline_blame_trailing = if showing_text_source
            && !blame_enabled
            && !is_editing
            && let Some(p) = path.clone()
        {
            self.build_file_preview_inline_blame_trailing(p, cx)
        } else {
            None
        };
        let app_weak = cx.weak_entity();
        ui::render_file_preview(
            ui::FilePreviewProps {
                path: path.as_deref(),
                preview: preview.as_ref(),
                error: error.as_deref(),
                editor_state,
                can_edit,
                is_editing,
                is_dirty,
                is_saving,
                search_open,
                span_highlights,
                decorations,
                selected_range,
                search_overlays,
                custom_renderer_view,
                custom_renderer_label,
                custom_renderer_supports_source_toggle,
                custom_renderer_active,
                blame: Some(self.blame_view_layer(cx)),
                file_history: Some(self.file_history_view_layer(cx)),
                inline_blame_trailing,
            },
            ui::FilePreviewCallbacks {
                on_toggle_markdown_rendered: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_markdown_preview(cx))
                            .ok();
                    }
                }),
                on_start_edit: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| app.enter_file_preview_edit(window, cx))
                            .ok();
                    }
                }),
                on_save_edit: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| {
                            app.save_active_file_preview_edit(cx);
                        })
                        .ok();
                    }
                }),
                on_cancel_edit: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| app.cancel_file_preview_edit(window, cx))
                            .ok();
                    }
                }),
                on_toggle_search: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search(window, cx))
                            .ok();
                    }
                }),
                on_set_encoding: Some(std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |encoding, _, cx| {
                        app.update(cx, |app, cx| app.set_active_file_encoding(encoding, cx))
                            .ok();
                    }
                })),
                pointer: Self::code_pointer_callbacks(
                    app_weak.clone(),
                    Some(std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |menu, window, cx| {
                            let Some(app) = app.upgrade() else {
                                return menu;
                            };
                            let Some(snap) = app
                                .update(cx, |app, cx| app.prepare_preview_context_menu(window, cx))
                            else {
                                return menu;
                            };
                            AppShell::populate_preview_context_menu(
                                app.downgrade(),
                                menu,
                                &snap,
                                window,
                                cx,
                            )
                        }
                    })),
                ),
                on_copy_path: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |path, _, cx| {
                        app.update(cx, |app, cx| app.copy_worktree_path(path, cx))
                            .ok();
                    }
                }),
                on_open_default: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |path, _, cx| {
                        app.update(cx, |app, cx| {
                            app.open_worktree_path_default(path, false, cx)
                        })
                        .ok();
                    }
                }),
                on_close: std::rc::Rc::new({
                    let app = app_weak;
                    move |_, window, cx| {
                        app.update(cx, |app, cx| {
                            if app.detached_diff_host.is_some() {
                                app.close_detached_diff_window(window, cx);
                            } else {
                                app.show_graph(cx);
                            }
                        })
                        .ok();
                    }
                }),
                on_request_redraw: Some(self.diff_center_redraw_callback()),
            },
            window,
            cx,
        )
        .into_any_element()
    }
}

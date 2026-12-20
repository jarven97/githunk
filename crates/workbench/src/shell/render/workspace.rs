use super::*;

impl AppShell {
    pub fn render_workspace_center(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let center_view = self
            .active_tab()
            .map(|tab| tab.read(cx).center_view())
            .unwrap_or(CenterView::Graph);
        match center_view {
            CenterView::Graph => {
                let Some(tab) = self.active_tab() else {
                    return div().into_any_element();
                };
                let author_filter = ui::author_filter_control(
                    ui::AuthorFilterStore {
                        comboboxes: &mut self.search_inputs.commit_author_filter_comboboxes,
                        subscriptions: &mut self.search_inputs.commit_author_filter_subscriptions,
                        authors: &mut self.search_inputs.commit_author_filter_authors,
                    },
                    cx,
                    window,
                    tab.clone(),
                    |app, scope, values, cx| {
                        app.set_commit_author_filter_for_scope(scope, values, cx);
                    },
                );
                let host_adapter = self.host_adapter.clone();
                let body_view = self.graph_ui.commit_graph_view.clone();
                let scroll_handle = self.graph_ui.commit_graph_scroll.clone();
                let horizontal_scroll = self.graph_ui.commit_graph_horizontal_scroll.clone();
                let column_widths = self.graph_ui.commit_graph_column_widths;
                let column_order = self.graph_ui.commit_graph_column_order;
                let hidden_columns = self.graph_ui.commit_graph_hidden_columns.clone();
                let column_drag_indicator = self.graph_ui.commit_graph_column_drag_indicator;
                let is_resizing =
                    self.graph_ui.commit_graph_resize_origin.is_some() && cx.has_active_drag();
                let commit_search_input = self.search_inputs.commit_search_input.clone();
                let commit_search_open = self.search_inputs.commit_search_open;
                let bisect_banner = self.render_bisect_banner(&tab, cx);
                let scroll_tab = tab.clone();
                let rendered = ui::render_commit_graph(
                    ui::CommitGraphProps {
                        tab,
                        body_view,
                        scroll_handle,
                        horizontal_scroll,
                        column_widths,
                        column_order,
                        hidden_columns: &hidden_columns,
                        column_drag_indicator,
                        is_resizing,
                        row_height: &mut self.graph_ui.commit_graph_row_height,
                        lane_step: &mut self.graph_ui.commit_graph_lane_step,
                        offset_y: &mut self.graph_ui.commit_graph_offset_y,
                        commit_search_input: &commit_search_input,
                        commit_search_open,
                        highlight_commit_chain: self.settings_form.settings.highlight_commit_chain,
                        author_filter,
                        bisect_banner,
                    },
                    host_adapter.commit_graph_callbacks(),
                    window,
                    cx,
                )
                .into_any_element();
                let should_defer_expand = self.graph_ui.commit_graph_offset_y > 0.0 && {
                    let tab_ref = scroll_tab.read(cx);
                    !tab_ref.history_loading()
                        && tab_ref.history_is_truncated()
                        && self.is_commit_graph_near_bottom(
                            tab_ref,
                            self.graph_ui.commit_graph_offset_y,
                        )
                };
                if should_defer_expand {
                    let app = cx.weak_entity();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.maybe_expand_history_for_scroll(cx);
                        })
                        .ok();
                    });
                }
                rendered
            }
            CenterView::Diff => {
                let Some(tab) = self.active_tab() else {
                    return div().into_any_element();
                };
                let target = tab.read(cx).active_diff_target();
                let is_worktree = matches!(target, Some(ActiveDiff::Worktree { .. }));
                let change = match target.as_ref() {
                    Some(ActiveDiff::Worktree { .. }) => tab.read(cx).selected_change().cloned(),
                    _ => None,
                };
                let (tab_id, active_diff, worktree) = {
                    let tab_ref = tab.read(cx);
                    let active_diff = match target.as_ref() {
                        Some(ActiveDiff::Comparison { .. }) => tab_ref.comparison_diff().cloned(),
                        _ => tab_ref.diff().cloned(),
                    };
                    (tab_ref.id, active_diff, tab_ref.active_worktree.clone())
                };
                let diff_state = match target.as_ref() {
                    Some(ActiveDiff::Comparison { comparison, path }) => {
                        self.comparison_diff_state(&tab, *comparison, path, cx)
                    }
                    _ => self.diff_state(&tab, cx),
                };
                if let Some(img_diff) = active_diff.as_ref().and_then(|d| d.image.as_ref()) {
                    self.file_tree_diff
                        .image_view
                        .sync_key(ui::image_view_key_for_diff(img_diff));
                }
                let change_is_conflict = change.as_ref().is_some_and(|c| c.is_conflict());
                let is_submodule_diff = active_diff.as_ref().is_some_and(|d| d.submodule.is_some());
                let is_text_conflict = is_worktree && change_is_conflict && !is_submodule_diff;
                if is_text_conflict && let Some(diff) = active_diff.as_ref() {
                    self.sync_conflict_editor_state(tab_id, &worktree, diff, window, cx);
                }
                let conflict_result_textarea =
                    is_text_conflict.then(|| self.ensure_conflict_result_textarea(window, cx));
                let search_left = self.search_inputs.diff_search_left_input.clone();
                let search_right = self.search_inputs.diff_search_right_input.clone();
                let review_comment = self.review.comment_input.clone();
                let tab_id = tab.read(cx).id;
                let view = self.file_tree_diff.diff_center_view.clone();
                view.update(cx, |view, cx| {
                    view.sync(
                        tab_id,
                        diff_state,
                        conflict_result_textarea,
                        search_left,
                        search_right,
                        review_comment,
                        cx,
                    );
                });
                div().size_full().child(view).into_any_element()
            }
            CenterView::FilePreview => {
                let Some(tab) = self.active_tab() else {
                    return div().into_any_element();
                };
                if let Some(githunk_git_types::RepoFilePreviewContent::Image(side)) =
                    tab.read(cx).file_preview().map(|p| &p.content)
                {
                    self.file_tree_diff
                        .image_view
                        .sync_key(ui::image_view_key_for_side(side));
                }
                let preview_editor = self.sync_file_preview_editor_state(window, cx);
                let diff_state = self.file_tree_diff.empty_diff_state.clone();
                let search_left = self.search_inputs.diff_search_left_input.clone();
                let search_right = self.search_inputs.diff_search_right_input.clone();
                let tab_id = tab.read(cx).id;
                let view = self.file_tree_diff.diff_center_view.clone();
                view.update(cx, |view, cx| {
                    view.sync(
                        tab_id,
                        diff_state,
                        preview_editor,
                        search_left,
                        search_right,
                        None,
                        cx,
                    );
                });
                div().size_full().child(view).into_any_element()
            }
        }
    }

    fn render_file_preview_center_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let (path, preview, error) = {
            let tab_ref = tab.read(cx);
            (
                tab_ref.file_preview_path().map(Path::to_path_buf),
                tab_ref.file_preview().cloned(),
                tab_ref.error.clone(),
            )
        };
        let markdown_rendered = self.file_tree_diff.diff_markdown_preview;
        let editor_state = self.file_tree_diff.file_preview_editor.clone();
        let empty_diff_state = self.file_tree_diff.empty_diff_state.clone();
        let colors = cx.theme().colors;
        let showing_text_source = preview.as_ref().is_some_and(|p| {
            matches!(
                p.content,
                githunk_git_types::RepoFilePreviewContent::Text { is_markdown, .. }
                    if !(is_markdown && markdown_rendered)
            )
        });
        let blame_enabled = self.file_tree_diff.diff_blame_enabled;
        if let Some(githunk_git_types::RepoFilePreviewContent::Image(side)) =
            preview.as_ref().map(|p| &p.content)
        {
            self.file_tree_diff
                .image_view
                .sync_key(ui::image_view_key_for_side(side));
        }
        let (span_highlights, mut decorations, search_overlays, search_open) =
            if showing_text_source && blame_enabled {
                self.prepare_code_search(&empty_diff_state, None, colors, cx)
            } else {
                (Vec::new(), Vec::new(), Vec::new(), false)
            };
        if showing_text_source
            && blame_enabled
            && let Some(cursor) = self.active_code_cursor(cx)
            && let Some(active_line_bg) = cx.theme().highlight_theme.style.editor_active_line
        {
            decorations.insert(
                0,
                DiffDecoration::new(DiffLineRange::new(
                    cursor.path().clone(),
                    cursor.side(),
                    cursor.line(),
                    cursor.line(),
                ))
                .with_background(active_line_bg),
            );
        }
        let selected_range = if showing_text_source {
            if blame_enabled {
                self.active_code_selection_range(cx)
            } else {
                path.as_ref().and_then(|p| {
                    self.file_preview_selected_line_range(&p.display().to_string(), cx)
                })
            }
        } else {
            None
        };
        let image_view = self.file_tree_diff.image_view.clone();
        let app_weak = cx.weak_entity();
        ui::render_file_preview(
            ui::FilePreviewProps {
                path: path.as_deref(),
                preview: preview.as_ref(),
                error: error.as_deref(),
                markdown_rendered,
                editor_state,
                search_open,
                span_highlights,
                decorations,
                selected_range,
                search_overlays,
                image_view: &image_view,
                blame: Some(self.blame_view_layer(cx)),
                file_history: Some(self.file_history_view_layer(cx)),
            },
            ui::FilePreviewCallbacks {
                on_toggle_markdown_rendered: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_markdown_preview(cx))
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
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.show_graph(cx)).ok();
                    }
                }),
                image_view: Self::image_view_callbacks(app_weak),
                on_request_redraw: Some(self.diff_center_redraw_callback()),
            },
            cx,
        )
        .into_any_element()
    }

    fn commit_detail_callbacks(&self, cx: &Context<Self>) -> ui::CommitDetailCallbacks {
        let mut callbacks = self.host_adapter.commit_detail_callbacks();
        let app_for_open = cx.weak_entity();
        callbacks.on_open_url = Some(std::rc::Rc::new(move |url, cx| {
            if let Some(app) = app_for_open.upgrade()
                && let Err(err) = app.read(cx).host.open_url(&url)
            {
                log::warn!("failed to open autolink url {url}: {err}");
            }
        }));
        callbacks
    }

    pub fn render_commit_detail_files_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().size_full().into_any_element();
        };
        let callbacks = self.commit_detail_callbacks(cx);
        ui::render_commit_detail_files_body(
            &tab,
            self.file_tree_diff.commit_file_tree.clone(),
            self.file_tree_diff.comparison_file_tree.clone(),
            Arc::clone(&self.file_tree_diff.commit_files_statuses),
            &callbacks,
            cx,
        )
    }

    pub(super) fn render_active_commit_detail(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let files_view = self.file_tree_diff.commit_detail_files_view.clone();
        let files_body = div().size_full().child(files_view).into_any_element();
        let mut callbacks = self.commit_detail_callbacks(cx);
        // Pre-compute autolink decorations for visible commit subjects/bodies
        // using `&self` directly so we never re-entrantly read `AppShell`
        // while GPUI holds a mutable borrow during `render`.
        let mut decorated_lines: HashMap<String, Vec<crate::plugin::TextDecoration>> =
            HashMap::new();
        {
            let tab_ref = tab.read(cx);
            let mut oids: Vec<[u8; 20]> = Vec::new();
            match tab_ref.comparison_target() {
                Some(Comparison::Commits(pair)) => {
                    oids.push(pair.base);
                    oids.push(pair.target);
                }
                Some(Comparison::Worktree { oid }) => {
                    oids.push(oid);
                }
                None => {
                    if let Some(oid) = tab_ref.selected_commit() {
                        oids.push(oid);
                    }
                }
            }
            for oid in oids {
                if let Some(commit) = tab_ref.commit_by_oid(oid) {
                    let subject = commit.subject.as_ref();
                    let decs = self.decorate_text(subject, cx);
                    if !decs.is_empty() {
                        decorated_lines.insert(subject.to_owned(), decs);
                    }
                    for line in commit.body.trim().lines() {
                        let decs = self.decorate_text(line, cx);
                        if !decs.is_empty() {
                            decorated_lines.insert(line.to_owned(), decs);
                        }
                    }
                }
            }
        }
        if !decorated_lines.is_empty() {
            callbacks.on_decorate_text = Some(std::rc::Rc::new(move |text, _| {
                decorated_lines.get(text).cloned().unwrap_or_default()
            }));
        }
        ui::render_commit_detail(
            ui::CommitDetailProps {
                tab,
                commit_file_tree: self.file_tree_diff.commit_file_tree.clone(),
                comparison_file_tree: self.file_tree_diff.comparison_file_tree.clone(),
                file_tree_view: self.file_tree_diff.commit_file_tree_view,
                file_statuses: Arc::clone(&self.file_tree_diff.commit_files_statuses),
                all_expanded: self.file_tree_diff.commit_files_all_expanded,
                commits_collapsed: self.file_tree_diff.cd_commits_collapsed,
                files_collapsed: self.file_tree_diff.commit_files_collapsed,
                review_collapsed: self.review_panel_collapsed,
                pane_stack: self.file_tree_diff.cd_pane_stack.clone(),
                review_pane: self.render_review_bar_pane_parts(cx),
                files_body_override: Some(files_body),
            },
            callbacks,
            cx,
        )
        .into_any_element()
    }

    pub fn render_diff_center_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        if tab.read(cx).center_view() == CenterView::FilePreview {
            return self.render_file_preview_center_body(cx);
        }
        let target = tab.read(cx).active_diff_target();
        let selected_path = target.as_ref().map(|target| target.path().to_path_buf());
        let error = tab.read(cx).error.clone();
        let is_worktree = matches!(target, Some(ActiveDiff::Worktree { .. }));
        let change = match target.as_ref() {
            Some(ActiveDiff::Worktree { .. }) => tab.read(cx).selected_change().cloned(),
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
        let (added, removed, diff_state) = match target.as_ref() {
            Some(ActiveDiff::Comparison { comparison, path }) => {
                let stats = active_diff
                    .as_ref()
                    .map(|diff| (diff.added, diff.removed))
                    .unwrap_or((0, 0));
                (
                    stats.0,
                    stats.1,
                    self.comparison_diff_state(&tab, *comparison, path, cx),
                )
            }
            _ => {
                let stats = active_diff
                    .as_ref()
                    .map(|diff| (diff.added, diff.removed))
                    .unwrap_or((0, 0));
                (stats.0, stats.1, self.diff_state(&tab, cx))
            }
        };
        let colors = cx.theme().colors;
        let active_patch_arc = active_diff.as_ref().map(|d| {
            if !d.full_patch.is_empty() {
                Arc::clone(&d.full_patch)
            } else {
                Arc::clone(&d.patch)
            }
        });
        let active_patch = active_patch_arc.as_deref().map(String::as_str);
        if let Some(img_diff) = active_diff.as_ref().and_then(|d| d.image.as_ref()) {
            self.file_tree_diff
                .image_view
                .sync_key(ui::image_view_key_for_diff(img_diff));
        }
        let change_is_conflict = change.as_ref().is_some_and(|c| c.is_conflict());
        let is_submodule_diff = active_diff.as_ref().is_some_and(|d| d.submodule.is_some());
        let is_text_conflict = is_worktree && change_is_conflict && !is_submodule_diff;
        let remaining_conflicted_files = tab
            .read(cx)
            .changes()
            .iter()
            .filter(|c| c.is_conflict())
            .count();
        let showing_structured_conflict =
            is_text_conflict && self.file_tree_diff.conflict_model.is_some();
        let (span_highlights, mut decorations, search_overlays, search_open) =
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
                self.build_code_search_overlays(DiffMode::Split, colors, cx)
            } else {
                self.prepare_code_search(&diff_state, active_patch, colors, cx)
            };
        if let Some(cursor) = self.active_code_cursor(cx)
            && let Some(active_line_bg) = cx.theme().highlight_theme.style.editor_active_line
        {
            decorations.insert(
                0,
                DiffDecoration::new(DiffLineRange::new(
                    cursor.path().clone(),
                    cursor.side(),
                    cursor.line(),
                    cursor.line(),
                ))
                .with_background(active_line_bg),
            );
        }
        let selected_range = self.active_code_selection_range(cx);
        let conflict_result_textarea =
            is_text_conflict.then(|| self.ensure_conflict_result_textarea(window, cx));
        let image_view = self.file_tree_diff.image_view.clone();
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
                == Some(pos.path().as_str()))
            .then_some((conflict_side, pos.line()))
        });
        let conflict_focus_handle = self.file_tree_diff.conflict_focus_handle.clone();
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
        let has_diff = active_diff.is_some();
        ui::render_diff(
            ui::DiffViewerProps {
                selected_path,
                old_path: active_diff.as_ref().and_then(|d| d.old_path.clone()),
                has_diff,
                error,
                is_worktree,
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
                image: active_diff.as_ref().and_then(|d| d.image.clone()),
                markdown_preview: active_diff
                    .as_ref()
                    .and_then(|d| d.markdown_preview.clone()),
                markdown_before: active_diff.as_ref().and_then(|d| d.markdown_before.clone()),
                patch: active_diff.as_ref().map(|d| Arc::clone(&d.patch)),
                overview_patch: active_patch_arc,
                active_hunk_index: self.file_tree_diff.active_hunk_index,
                markdown_preview_active: self.file_tree_diff.diff_markdown_preview,
                split_ratio: self.file_tree_diff.diff_split_ratio,
                full_context: self.file_tree_diff.diff_full_context,
                inline_mode: self.file_tree_diff.diff_inline_mode,
                search_open,
                span_highlights,
                decorations,
                selected_range,
                search_overlays,
                image_view,
                review: (!is_worktree).then(|| self.review_diff_layer(cx)).flatten(),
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
                    Self::image_view_callbacks(app_weak.clone()),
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
                diff_cb.on_request_redraw = Some(self.diff_center_redraw_callback());
                diff_cb
            },
            cx,
        )
        .into_any_element()
    }

    fn diff_center_redraw_callback(&self) -> std::rc::Rc<dyn Fn(&mut App)> {
        let view = self.file_tree_diff.diff_center_view.downgrade();
        std::rc::Rc::new(move |cx: &mut App| {
            let view = view.clone();
            cx.defer(move |cx| {
                view.update(cx, |_, cx| cx.notify()).ok();
            });
        })
    }

    fn review_diff_layer(&self, cx: &mut Context<Self>) -> Option<ui::ReviewDiffLayer> {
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
                Some(ui::ReviewAnnotationData {
                    id: comment.id.clone(),
                    path: comment.path.clone(),
                    side,
                    line,
                    end_line,
                    severity: comment.severity,
                    category: comment.category,
                    resolved: comment.resolved,
                    body: comment.body.clone(),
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
        let composer = self
            .review
            .active_popover
            .as_ref()
            .filter(|active| active.mode == review::ReviewPopoverMode::Compose)
            .and_then(|_| {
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
                Some(ui::ReviewPopoverComposerData {
                    target_label: format!("{} · {target_label}", pending.path),
                    comment_input,
                    severity: self.review.pending_severity,
                    category: self.review.pending_category,
                    is_editing: self.review.editing_comment_id.is_some(),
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
        Some(ui::ReviewDiffLayer {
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
        })
    }

    fn render_review_bar_pane_parts(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, AnyElement)> {
        let state = self.review_panel_state(cx)?;
        let app_weak = cx.weak_entity();
        let on_set_finish_tab: ui::ReviewBoolCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |open, cx| {
                app.update(cx, |app, cx| app.set_finish_popover_open(open, cx))
                    .ok();
            }
        });
        let on_set_filter: ui::ReviewFilterCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |filter, cx| {
                app.update(cx, |app, cx| app.set_comment_filter(filter, cx))
                    .ok();
            }
        });
        let on_set_verdict: ui::ReviewVerdictCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |verdict, cx| {
                app.update(cx, |app, cx| app.set_review_verdict(verdict, cx))
                    .ok();
            }
        });
        let on_jump_comment: ui::ReviewStringWindowCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, window, cx| {
                app.update(cx, |app, cx| app.jump_to_review_comment(id, window, cx))
                    .ok();
            }
        });
        let on_copy_comment: ui::ReviewStringCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, cx| {
                app.update(cx, |app, cx| app.copy_review_comment_markdown(id, cx))
                    .ok();
            }
        });
        let on_edit_comment: ui::ReviewStringWindowCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, window, cx| {
                app.update(cx, |app, cx| app.begin_edit_review_comment(id, window, cx))
                    .ok();
            }
        });
        let on_toggle_resolved: ui::ReviewStringCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, cx| {
                app.update(cx, |app, cx| app.toggle_review_comment_resolved(id, cx))
                    .ok();
            }
        });
        let on_delete_comment: ui::ReviewStringCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, cx| {
                app.update(cx, |app, cx| app.delete_review_comment(id, cx))
                    .ok();
            }
        });
        let on_toggle_bookmark: ui::ReviewActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |cx| {
                app.update(cx, |app, cx| app.toggle_bookmark_advance(cx))
                    .ok();
            }
        });
        let on_preview_markdown: ui::ReviewWindowActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |window, cx| {
                app.update(cx, |app, cx| app.preview_review_markdown(window, cx))
                    .ok();
            }
        });
        let on_copy: ui::ReviewActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |cx| {
                app.update(cx, |app, cx| app.copy_review_markdown(cx)).ok();
            }
        });
        let on_export_markdown: ui::ReviewActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |cx| {
                app.update(cx, |app, cx| app.export_review_markdown_file(cx))
                    .ok();
            }
        });
        let on_export_multi_repo: ui::ReviewWindowActionCallback = std::rc::Rc::new({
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
        let on_save: ui::ReviewWindowActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |window, cx| {
                app.update(cx, |app, cx| app.save_review(window, cx)).ok();
            }
        });
        let on_toggle_collapsed: ui::ReviewActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |cx| {
                app.update(cx, |app, cx| app.toggle_review_panel_collapsed(cx))
                    .ok();
            }
        });
        let on_toggle_annotations_visible: ui::ReviewActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |cx| {
                app.update(cx, |app, cx| app.toggle_annotations_visible(cx))
                    .ok();
            }
        });
        let props = ui::ReviewBarProps {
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
        Some(ui::render_review_bar_pane_parts(
            props,
            ui::ReviewBarCallbacks {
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

    pub(super) fn render_working_tree_inspector(&self, cx: &mut Context<Self>) -> AnyElement {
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

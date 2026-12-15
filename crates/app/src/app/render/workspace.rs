use super::*;

impl GitHunk {
    pub(crate) fn render_workspace_center(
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
                let app_weak = cx.weak_entity();
                let sidebar_host = self.sidebar_host.clone();
                let body_host = ui::CommitGraphBodyHost {
                    is_resizing: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |cx| {
                            cx.has_active_drag()
                                && app.upgrade().is_some_and(|app| {
                                    app.read(cx).graph_ui.commit_graph_resize_origin.is_some()
                                })
                        }
                    }),
                    on_select_working_tree: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |cx| {
                            app.update(cx, |app, cx| app.select_working_tree(cx)).ok();
                        }
                    }),
                    on_toggle_working_tree_selection: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |window, cx| {
                            app.update(cx, |app, cx| {
                                app.toggle_working_tree_selection(window, cx);
                            })
                            .ok();
                        }
                    }),
                    on_checkout_local_branch: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |branch, cx| {
                            app.update(cx, |app, cx| app.checkout_local_branch_ref(branch, cx))
                                .ok();
                        }
                    }),
                    on_checkout_remote_branch: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |remote_branch, window, cx| {
                            app.update(cx, |app, cx| {
                                app.checkout_remote_branch_ref(remote_branch, window, cx);
                            })
                            .ok();
                        }
                    }),
                    on_toggle_commit_selection: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |oid, window, cx| {
                            app.update(cx, |app, cx| {
                                app.toggle_commit_selection(oid, window, cx);
                            })
                            .ok();
                        }
                    }),
                    on_select_commit: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |oid, cx| {
                            app.update(cx, |app, cx| app.select_commit(oid, cx)).ok();
                        }
                    }),
                    on_scroll_offset_y: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |offset_y, cx| {
                            app.update(cx, |app, cx| {
                                app.on_commit_graph_scrolled(offset_y, cx);
                            })
                            .ok();
                        }
                    }),
                    on_stash_changes: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |cx| {
                            app.update(cx, |app, cx| app.stash_changes(false, cx)).ok();
                        }
                    }),
                    on_stage_all: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |cx| {
                            app.update(cx, |app, cx| app.stage_all(cx)).ok();
                        }
                    }),
                    on_unstage_all: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |cx| {
                            app.update(cx, |app, cx| app.unstage_all(cx)).ok();
                        }
                    }),
                    on_discard_all: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |window, cx| {
                            app.update(cx, |app, cx| app.confirm_discard_all(window, cx))
                                .ok();
                        }
                    }),
                    sidebar_host,
                };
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
                    ui::CommitGraphCallbacks {
                        body_host,
                        on_start_resize: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |x, column, cx| {
                                app.update(cx, |app, cx| {
                                    app.graph_ui.commit_graph_resize_origin =
                                        Some((x, column, app.graph_ui.commit_graph_column_widths));
                                    cx.notify();
                                })
                                .ok();
                            }
                        }),
                        on_drag_resize: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |position_x, cx| {
                                app.update(cx, |app, cx| {
                                    let Some((start_x, column, start_widths)) =
                                        app.graph_ui.commit_graph_resize_origin
                                    else {
                                        return;
                                    };
                                    let visible = app.graph_ui.visible_columns();
                                    let available_width = ui::available_table_width_for(
                                        f32::from(
                                            app.graph_ui.commit_graph_scroll.bounds().size.width,
                                        ),
                                        visible.len(),
                                    );
                                    app.graph_ui.commit_graph_column_widths =
                                        ui::resize_column_widths_for(
                                            start_widths,
                                            &visible,
                                            column,
                                            f32::from(position_x - px(start_x)),
                                            available_width,
                                        );
                                    cx.notify();
                                })
                                .ok();
                            }
                        }),
                        on_end_resize: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |cx| {
                                app.update(cx, |app, cx| {
                                    if app.graph_ui.commit_graph_resize_origin.take().is_some() {
                                        app.settings_form.settings.commit_graph_column_widths =
                                            Some(app.graph_ui.commit_graph_column_widths);
                                        app.save_settings();
                                        cx.notify();
                                    }
                                })
                                .ok();
                            }
                        }),
                        on_reset_column_width: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |column, cx| {
                                app.update(cx, |app, cx| {
                                    let visible = app.graph_ui.visible_columns();
                                    let available_width = ui::available_table_width_for(
                                        f32::from(
                                            app.graph_ui.commit_graph_scroll.bounds().size.width,
                                        ),
                                        visible.len(),
                                    );
                                    app.graph_ui.commit_graph_column_widths =
                                        ui::reset_column_widths_for(
                                            app.graph_ui.commit_graph_column_widths,
                                            &visible,
                                            column,
                                            available_width,
                                        );
                                    app.settings_form.settings.commit_graph_column_widths =
                                        Some(app.graph_ui.commit_graph_column_widths);
                                    app.save_settings();
                                    cx.notify();
                                })
                                .ok();
                            }
                        }),
                        on_drag_column_move: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |indicator, cx| {
                                app.update(cx, |app, cx| {
                                    app.set_commit_graph_column_drag_indicator(indicator, cx);
                                })
                                .ok();
                            }
                        }),
                        on_drop_column: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |dragged, target, cx| {
                                app.update(cx, |app, cx| {
                                    app.drop_commit_graph_column(dragged, target, cx);
                                })
                                .ok();
                            }
                        }),
                        on_toggle_column_visibility: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |column, cx| {
                                app.update(cx, |app, cx| {
                                    app.toggle_commit_graph_column_visibility(column, cx);
                                })
                                .ok();
                            }
                        }),
                        on_reset_columns: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |cx| {
                                app.update(cx, |app, cx| {
                                    app.reset_commit_graph_columns(cx);
                                })
                                .ok();
                            }
                        }),
                        on_scroll_to_top: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |cx| {
                                app.update(cx, |app, cx| {
                                    app.handle_commit_graph_header_double_click(cx);
                                })
                                .ok();
                            }
                        }),
                        on_step_search: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |forward, cx| {
                                app.update(cx, |app, cx| app.step_commit_search(forward, cx))
                                    .ok();
                            }
                        }),
                        on_set_search_options: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |options, cx| {
                                app.update(cx, |app, cx| {
                                    app.set_commit_search_options(options, cx);
                                })
                                .ok();
                            }
                        }),
                        on_clear_search: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |window, cx| {
                                app.update(cx, |app, cx| app.clear_commit_search(window, cx))
                                    .ok();
                            }
                        }),
                        on_clear_visibility: std::rc::Rc::new(move |cx| {
                            app_weak
                                .update(cx, |app, cx| {
                                    if let Some(tab) = app.active_tab() {
                                        app.clear_history_visibility(&tab, cx);
                                    }
                                })
                                .ok();
                        }),
                    },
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
                let key = self.diff_center_cache_key(&tab, &diff_state, window, cx);
                let search_left = self.search_inputs.diff_search_left_input.clone();
                let search_right = self.search_inputs.diff_search_right_input.clone();
                let review_comment = self.review.comment_input.clone();
                let tab_id = tab.read(cx).id;
                let view = self.file_tree_diff.diff_center_view.clone();
                view.update(cx, |view, cx| {
                    view.sync(
                        tab_id,
                        key,
                        diff_state,
                        conflict_result_textarea,
                        search_left,
                        search_right,
                        review_comment,
                        cx,
                    );
                });
                view.cached(gpui_kit::StyleRefinement::default().size_full())
                    .into_any_element()
            }
            CenterView::FilePreview => {
                let Some(tab) = self.active_tab() else {
                    return div().into_any_element();
                };
                if let Some(githunk_git_core::RepoFilePreviewContent::Image(side)) =
                    tab.read(cx).file_preview().map(|p| &p.content)
                {
                    self.file_tree_diff
                        .image_view
                        .sync_key(ui::image_view_key_for_side(side));
                }
                let preview_editor = self.sync_file_preview_editor_state(window, cx);
                let diff_state = self.file_tree_diff.empty_diff_state.clone();
                let key =
                    self.file_preview_center_cache_key(&tab, preview_editor.as_ref(), window, cx);
                let search_left = self.search_inputs.diff_search_left_input.clone();
                let search_right = self.search_inputs.diff_search_right_input.clone();
                let tab_id = tab.read(cx).id;
                let view = self.file_tree_diff.diff_center_view.clone();
                view.update(cx, |view, cx| {
                    view.sync(
                        tab_id,
                        key,
                        diff_state,
                        preview_editor,
                        search_left,
                        search_right,
                        None,
                        cx,
                    );
                });
                view.cached(gpui_kit::StyleRefinement::default().size_full())
                    .into_any_element()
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
                githunk_git_core::RepoFilePreviewContent::Text { is_markdown, .. }
                    if !(is_markdown && markdown_rendered)
            )
        });
        let blame_enabled = self.file_tree_diff.diff_blame_enabled;
        if let Some(githunk_git_core::RepoFilePreviewContent::Image(side)) =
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
                            GitHunk::populate_preview_context_menu(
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
        let app_weak = cx.weak_entity();
        ui::CommitDetailCallbacks {
            on_select_commit_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, _, cx| {
                    app.update(cx, |app, cx| app.select_commit_path(path, cx))
                        .ok();
                }
            }),
            on_select_comparison_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, _, cx| {
                    app.update(cx, |app, cx| app.select_comparison_path(path, cx))
                        .ok();
                }
            }),
            on_append_open_with: std::rc::Rc::new({
                let app = app_weak.clone();
                move |menu, path, window, cx| {
                    GitHunk::append_open_with_menu_for_path(
                        app.clone(),
                        menu,
                        path,
                        true,
                        window,
                        cx,
                    )
                }
            }),
            on_copy_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, cx| {
                    app.update(cx, |app, cx| app.copy_worktree_path(path, cx))
                        .ok();
                }
            }),
            on_swap_comparison: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| app.swap_comparison(cx)).ok();
                }
            }),
            on_set_file_tree_view: std::rc::Rc::new({
                let app = app_weak.clone();
                move |view, cx| {
                    app.update(cx, |app, cx| app.set_commit_file_tree_view(view, cx))
                        .ok();
                }
            }),
            on_set_all_expanded: std::rc::Rc::new({
                let app = app_weak.clone();
                move |expanded, cx| {
                    app.update(cx, |app, cx| {
                        app.set_all_commit_file_items_expanded(expanded, cx)
                    })
                    .ok();
                }
            }),
            on_toggle_commits_collapsed: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.cd_commits_collapsed =
                            !app.file_tree_diff.cd_commits_collapsed;
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_toggle_files_collapsed: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.commit_files_collapsed =
                            !app.file_tree_diff.commit_files_collapsed;
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_close: std::rc::Rc::new(move |cx| {
                app_weak
                    .update(cx, |app, cx| app.select_working_tree(cx))
                    .ok();
            }),
        }
    }

    fn commit_detail_files_cache_key(&self, tab: &Entity<RepoTab>, cx: &App) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let tab_ref = tab.read(cx);
        tab_ref.id.hash(&mut h);
        tab_ref.active_worktree.hash(&mut h);
        if let Some(target) = tab_ref.comparison_target() {
            1u8.hash(&mut h);
            target.hash(&mut h);
            let files = tab_ref.comparison_files(target).unwrap_or_default();
            (files.as_ptr() as usize).hash(&mut h);
            files.len().hash(&mut h);
            tab_ref.comparison_files_loading(target).hash(&mut h);
        } else if let Some(oid) = tab_ref.selected_commit() {
            2u8.hash(&mut h);
            oid.hash(&mut h);
            let files = tab_ref.commit_files(oid).unwrap_or_default();
            (files.as_ptr() as usize).hash(&mut h);
            files.len().hash(&mut h);
            tab_ref.commit_files_loading(oid).hash(&mut h);
        } else {
            0u8.hash(&mut h);
        }
        std::mem::discriminant(&self.file_tree_diff.commit_file_tree_view).hash(&mut h);
        (Arc::as_ptr(&self.file_tree_diff.commit_files_statuses) as usize).hash(&mut h);
        self.file_tree_diff.commit_files_statuses.len().hash(&mut h);
        let theme = cx.theme();
        std::mem::discriminant(&theme.mode).hash(&mut h);
        theme.colors.primary.h.to_bits().hash(&mut h);
        theme.colors.primary.s.to_bits().hash(&mut h);
        theme.colors.primary.l.to_bits().hash(&mut h);
        theme.colors.sidebar.l.to_bits().hash(&mut h);
        crate::i18n::current().hash(&mut h);
        current_ui_zoom(cx).to_bits().hash(&mut h);
        h.finish()
    }

    pub(crate) fn render_commit_detail_files_body(&self, cx: &mut Context<Self>) -> AnyElement {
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
        let files_key = self.commit_detail_files_cache_key(&tab, cx);
        let files_view = self.file_tree_diff.commit_detail_files_view.clone();
        files_view.update(cx, |view, cx| view.sync(files_key, cx));
        let files_body = files_view
            .cached(gpui_kit::StyleRefinement::default().size_full())
            .into_any_element();
        let callbacks = self.commit_detail_callbacks(cx);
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

    fn diff_center_cache_key(
        &self,
        tab: &Entity<RepoTab>,
        diff_state: &Entity<DiffState>,
        window: &Window,
        cx: &App,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        0u8.hash(&mut h);

        let tab_ref = tab.read(cx);
        tab_ref.id.hash(&mut h);
        tab_ref.active_worktree.hash(&mut h);
        let target = tab_ref.active_diff_target();
        target.hash(&mut h);
        tab_ref.diff().is_some().hash(&mut h);
        tab_ref.error.hash(&mut h);
        tab_ref.busy.is_some().hash(&mut h);
        tab_ref
            .active_toolbar_op
            .map(|op| std::mem::discriminant(&op))
            .hash(&mut h);
        if let Some(path) = target.as_ref().map(|t| t.path()) {
            tab_ref.is_viewed(path).hash(&mut h);
        }
        let active_diff = match target.as_ref() {
            Some(ActiveDiff::Comparison { .. }) => tab_ref.comparison_diff(),
            _ => tab_ref.diff(),
        };
        if let Some(diff) = active_diff {
            diff.path.hash(&mut h);
            diff.added.hash(&mut h);
            diff.removed.hash(&mut h);
            (Arc::as_ptr(&diff.patch) as usize).hash(&mut h);
            diff.patch.len().hash(&mut h);
            (Arc::as_ptr(&diff.full_patch) as usize).hash(&mut h);
            diff.full_patch.len().hash(&mut h);
            diff.submodule.is_some().hash(&mut h);
            if let Some(sub) = &diff.submodule {
                sub.before_oid.hash(&mut h);
                sub.after_oid.hash(&mut h);
                sub.dirty.hash(&mut h);
                tab_ref
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.submodules.iter().any(|p| p == &diff.path))
                    .hash(&mut h);
                tab_ref
                    .snapshot
                    .as_ref()
                    .map(|s| s.sidebar_fingerprint)
                    .hash(&mut h);
            }
            diff.image
                .as_ref()
                .map(ui::image_view_key_for_diff)
                .hash(&mut h);
            diff.markdown_preview
                .as_ref()
                .map(|m| (Arc::as_ptr(m) as usize, m.len()))
                .hash(&mut h);
            diff.markdown_before
                .as_ref()
                .map(|m| (Arc::as_ptr(m) as usize, m.len()))
                .hash(&mut h);
        } else {
            0u8.hash(&mut h);
        }
        if matches!(target, Some(ActiveDiff::Worktree { .. })) {
            if let Some(change) = tab_ref.selected_change() {
                change.path.hash(&mut h);
                change
                    .staged
                    .map(|k| std::mem::discriminant(&k))
                    .hash(&mut h);
                change
                    .unstaged
                    .map(|k| std::mem::discriminant(&k))
                    .hash(&mut h);
                change.is_conflict().hash(&mut h);
            }
            tab_ref
                .changes()
                .iter()
                .filter(|c| c.is_conflict())
                .count()
                .hash(&mut h);
        }
        let ds = diff_state.read(cx);
        diff_state.entity_id().hash(&mut h);
        ds.files().len().hash(&mut h);
        std::mem::discriminant(&ds.mode()).hash(&mut h);
        if let Some(sel) = ds.selected_lines() {
            sel.path().hash(&mut h);
            std::mem::discriminant(&sel.side()).hash(&mut h);
            sel.start().hash(&mut h);
            sel.end().hash(&mut h);
        }

        let ftd = &self.file_tree_diff;
        std::mem::discriminant(&ftd.diff_mode).hash(&mut h);
        ftd.active_hunk_index.hash(&mut h);
        ftd.diff_markdown_preview.hash(&mut h);
        ftd.diff_split_ratio.to_bits().hash(&mut h);
        ftd.diff_full_context.hash(&mut h);
        std::mem::discriminant(&ftd.diff_inline_mode).hash(&mut h);
        ftd.diff_blame_enabled.hash(&mut h);
        ftd.blame_expanded_line.hash(&mut h);
        ftd.blame_rev_override.hash(&mut h);
        ftd.blame_rev_stack.len().hash(&mut h);
        if ftd.diff_blame_enabled
            && let Some(key) = self.active_blame_key(cx)
        {
            match ftd.blame_cache.peek(&key) {
                None => 0u8.hash(&mut h),
                Some(BlameCacheEntry::Loading) => 1u8.hash(&mut h),
                Some(BlameCacheEntry::Loaded(b)) => {
                    2u8.hash(&mut h);
                    (Arc::as_ptr(b) as usize).hash(&mut h);
                }
                Some(BlameCacheEntry::Failed(err)) => {
                    3u8.hash(&mut h);
                    err.hash(&mut h);
                }
            }
        }
        ftd.file_history_open.hash(&mut h);
        ftd.file_history_range.hash(&mut h);
        ftd.file_history_expanded_oid.hash(&mut h);
        if ftd.file_history_open
            && let Some(key) = self.active_file_history_key(cx)
        {
            match ftd.file_history_cache.peek(&key) {
                None => 0u8.hash(&mut h),
                Some(FileHistoryCacheEntry::Loading) => 1u8.hash(&mut h),
                Some(FileHistoryCacheEntry::Loaded(list)) => {
                    2u8.hash(&mut h);
                    (Arc::as_ptr(list) as usize).hash(&mut h);
                }
                Some(FileHistoryCacheEntry::Failed(err)) => {
                    3u8.hash(&mut h);
                    err.hash(&mut h);
                }
            }
        }
        ftd.image_view.zoom.to_bits().hash(&mut h);
        ftd.image_view.pan_x.to_bits().hash(&mut h);
        ftd.image_view.pan_y.to_bits().hash(&mut h);
        ftd.image_view.is_dragging().hash(&mut h);
        ftd.image_view.key.hash(&mut h);

        std::mem::discriminant(&ftd.conflict_view_mode).hash(&mut h);
        ftd.conflict_show_base.hash(&mut h);
        ftd.conflict_inline_editing.hash(&mut h);
        ftd.conflict_model_key.hash(&mut h);
        if let Some(model) = ftd.conflict_model.as_ref() {
            model.id.hash(&mut h);
            model.active_hunk.hash(&mut h);
            model.is_ready_to_save().hash(&mut h);
            model.can_undo().hash(&mut h);
            model.can_redo().hash(&mut h);
            model
                .manual_override
                .as_ref()
                .map(|s| (s.len(), s.as_ptr() as usize))
                .hash(&mut h);
            for seg in &model.segments {
                if let ui::ConflictSegment::Conflict(hunk) = seg {
                    std::mem::discriminant(&hunk.choice).hash(&mut h);
                }
            }
        }
        ftd.conflict_result_textarea
            .as_ref()
            .map(Entity::entity_id)
            .hash(&mut h);
        self.active_code_cursor(cx).hash(&mut h);
        ftd.code_text_dragging.hash(&mut h);
        ftd.code_text_drag_anchor.hash(&mut h);
        ftd.code_text_drag_focus.hash(&mut h);

        let ds_search = &self.search_inputs.diff_search;
        for side in [&ds_search.left, &ds_search.right] {
            side.open.hash(&mut h);
            side.query.hash(&mut h);
            side.options.case_sensitive.hash(&mut h);
            side.options.whole_word.hash(&mut h);
            side.options.regex.hash(&mut h);
            side.matches.len().hash(&mut h);
            side.active_index.hash(&mut h);
            side.regex_error.hash(&mut h);
        }
        ds_search.selection_term.hash(&mut h);
        ds_search
            .selection_side
            .map(|s| std::mem::discriminant(&s))
            .hash(&mut h);
        ds_search.multi_selected.len().hash(&mut h);
        ds_search.multi_cursor.hash(&mut h);

        self.review.annotations_visible.hash(&mut h);
        if let Some(pop) = self.review.active_popover.as_ref() {
            pop.anchor.hash(&mut h);
            std::mem::discriminant(&pop.mode).hash(&mut h);
        }
        if let Some(pending) = self.review.pending.as_ref() {
            pending.path.hash(&mut h);
            pending.side.hash(&mut h);
            pending.start_line.hash(&mut h);
            pending.end_line.hash(&mut h);
        }
        std::mem::discriminant(&self.review.pending_severity).hash(&mut h);
        std::mem::discriminant(&self.review.pending_category).hash(&mut h);
        self.review.editing_comment_id.hash(&mut h);
        self.review
            .comment_input
            .as_ref()
            .map(Entity::entity_id)
            .hash(&mut h);
        if let Some(ctx) = self.review_context(cx) {
            ctx.key.hash(&mut h);
            if let Some(draft) = self.review.drafts.get(&ctx.key) {
                draft.comments.len().hash(&mut h);
                for c in &draft.comments {
                    c.id.hash(&mut h);
                    c.resolved.hash(&mut h);
                    std::mem::discriminant(&c.severity).hash(&mut h);
                    std::mem::discriminant(&c.category).hash(&mut h);
                    c.body.hash(&mut h);
                    c.start_line.hash(&mut h);
                    c.end_line.hash(&mut h);
                }
            }
        }

        let theme = cx.theme();
        std::mem::discriminant(&theme.mode).hash(&mut h);
        theme.colors.primary.h.to_bits().hash(&mut h);
        theme.colors.primary.s.to_bits().hash(&mut h);
        theme.colors.primary.l.to_bits().hash(&mut h);
        theme.colors.background.l.to_bits().hash(&mut h);
        crate::i18n::current().hash(&mut h);
        current_ui_zoom(cx).to_bits().hash(&mut h);
        f32::from(window.rem_size()).to_bits().hash(&mut h);

        h.finish()
    }

    fn file_preview_center_cache_key(
        &self,
        tab: &Entity<RepoTab>,
        preview_editor: Option<&Entity<EditorState>>,
        window: &Window,
        cx: &App,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        1u8.hash(&mut h);

        let tab_ref = tab.read(cx);
        tab_ref.id.hash(&mut h);
        tab_ref.active_worktree.hash(&mut h);
        tab_ref.file_preview_path().hash(&mut h);
        tab_ref.error.hash(&mut h);
        if let Some(preview) = tab_ref.file_preview() {
            1u8.hash(&mut h);
            preview.path.hash(&mut h);
            match &preview.content {
                githunk_git_core::RepoFilePreviewContent::Text {
                    text, is_markdown, ..
                } => {
                    1u8.hash(&mut h);
                    (text.as_ptr() as usize).hash(&mut h);
                    text.len().hash(&mut h);
                    is_markdown.hash(&mut h);
                }
                githunk_git_core::RepoFilePreviewContent::Image(side) => {
                    2u8.hash(&mut h);
                    ui::image_view_key_for_side(side).hash(&mut h);
                }
                githunk_git_core::RepoFilePreviewContent::Binary { size_bytes } => {
                    3u8.hash(&mut h);
                    size_bytes.hash(&mut h);
                }
                githunk_git_core::RepoFilePreviewContent::TooLarge { size_bytes } => {
                    4u8.hash(&mut h);
                    size_bytes.hash(&mut h);
                }
                githunk_git_core::RepoFilePreviewContent::Submodule { oid, dirty } => {
                    5u8.hash(&mut h);
                    oid.hash(&mut h);
                    dirty.hash(&mut h);
                }
                githunk_git_core::RepoFilePreviewContent::Missing => {
                    6u8.hash(&mut h);
                }
            }
        } else {
            0u8.hash(&mut h);
        }

        if let Some(editor) = preview_editor {
            1u8.hash(&mut h);
            editor.entity_id().hash(&mut h);
            let sel = editor.read(cx).selected_range();
            sel.start.hash(&mut h);
            sel.end.hash(&mut h);
        } else {
            0u8.hash(&mut h);
        }

        let ftd = &self.file_tree_diff;
        ftd.diff_markdown_preview.hash(&mut h);
        ftd.diff_blame_enabled.hash(&mut h);
        ftd.blame_expanded_line.hash(&mut h);
        ftd.blame_rev_override.hash(&mut h);
        ftd.blame_rev_stack.len().hash(&mut h);
        if ftd.diff_blame_enabled
            && let Some(key) = self.active_blame_key(cx)
        {
            match ftd.blame_cache.peek(&key) {
                None => 0u8.hash(&mut h),
                Some(BlameCacheEntry::Loading) => 1u8.hash(&mut h),
                Some(BlameCacheEntry::Loaded(b)) => {
                    2u8.hash(&mut h);
                    (Arc::as_ptr(b) as usize).hash(&mut h);
                }
                Some(BlameCacheEntry::Failed(err)) => {
                    3u8.hash(&mut h);
                    err.hash(&mut h);
                }
            }
        }
        ftd.file_history_open.hash(&mut h);
        ftd.file_history_range.hash(&mut h);
        ftd.file_history_expanded_oid.hash(&mut h);
        if ftd.file_history_open
            && let Some(key) = self.active_file_history_key(cx)
        {
            match ftd.file_history_cache.peek(&key) {
                None => 0u8.hash(&mut h),
                Some(FileHistoryCacheEntry::Loading) => 1u8.hash(&mut h),
                Some(FileHistoryCacheEntry::Loaded(list)) => {
                    2u8.hash(&mut h);
                    (Arc::as_ptr(list) as usize).hash(&mut h);
                }
                Some(FileHistoryCacheEntry::Failed(err)) => {
                    3u8.hash(&mut h);
                    err.hash(&mut h);
                }
            }
        }
        ftd.image_view.zoom.to_bits().hash(&mut h);
        ftd.image_view.pan_x.to_bits().hash(&mut h);
        ftd.image_view.pan_y.to_bits().hash(&mut h);
        ftd.image_view.is_dragging().hash(&mut h);
        ftd.image_view.key.hash(&mut h);
        self.active_code_cursor(cx).hash(&mut h);
        ftd.code_text_dragging.hash(&mut h);
        ftd.code_text_drag_anchor.hash(&mut h);
        ftd.code_text_drag_focus.hash(&mut h);

        let ds_search = &self.search_inputs.diff_search;
        for side in [&ds_search.left, &ds_search.right] {
            side.open.hash(&mut h);
            side.query.hash(&mut h);
            side.options.case_sensitive.hash(&mut h);
            side.options.whole_word.hash(&mut h);
            side.options.regex.hash(&mut h);
            side.matches.len().hash(&mut h);
            side.active_index.hash(&mut h);
            side.regex_error.hash(&mut h);
        }
        ds_search.selection_term.hash(&mut h);
        ds_search
            .selection_side
            .map(|s| std::mem::discriminant(&s))
            .hash(&mut h);
        ds_search.multi_selected.len().hash(&mut h);
        ds_search.multi_cursor.hash(&mut h);

        let theme = cx.theme();
        std::mem::discriminant(&theme.mode).hash(&mut h);
        theme.colors.primary.h.to_bits().hash(&mut h);
        theme.colors.primary.s.to_bits().hash(&mut h);
        theme.colors.primary.l.to_bits().hash(&mut h);
        theme.colors.background.l.to_bits().hash(&mut h);
        crate::i18n::current().hash(&mut h);
        current_ui_zoom(cx).to_bits().hash(&mut h);
        f32::from(window.rem_size()).to_bits().hash(&mut h);

        h.finish()
    }

    pub(crate) fn render_diff_center_body(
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
        let has_diff = tab.read(cx).diff().is_some();
        let error = tab.read(cx).error.clone();
        let is_worktree = matches!(target, Some(ActiveDiff::Worktree { .. }));
        let change = match target.as_ref() {
            Some(ActiveDiff::Worktree { .. }) => tab.read(cx).selected_change().cloned(),
            _ => None,
        };
        let (tab_id, active_diff, submodule_exists, busy, active_op, viewed) = {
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
                        && Self::resolve_submodule_entry_path(&tab_ref.active_worktree, sub_path)
                            .is_some()
                });
            let busy = tab_ref.busy.is_some();
            let active_op = tab_ref.active_toolbar_op;
            let viewed = selected_path
                .as_ref()
                .is_some_and(|path| tab_ref.is_viewed(path));
            (
                tab_ref.id,
                active_diff,
                submodule_exists,
                busy,
                active_op,
                viewed,
            )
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
        if is_text_conflict && let Some(diff) = active_diff.as_ref() {
            let worktree = tab.read(cx).active_worktree.clone();
            self.sync_conflict_editor_state(tab_id, &worktree, diff, window, cx);
        }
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
                        GitHunk::populate_conflict_context_menu(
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
        ui::render_diff(
            ui::DiffViewerProps {
                selected_path,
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
                viewed,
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
                review: self.review_diff_layer(cx),
                blame: Some(self.blame_view_layer(cx)),
                file_history: Some(self.file_history_view_layer(cx)),
                conflict: conflict_layer,
            },
            ui::DiffViewerCallbacks {
                on_set_mode: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |state, mode, _, cx| {
                        app.update(cx, |app, cx| app.set_diff_mode(&state, mode, cx))
                            .ok();
                    }
                }),
                on_set_split_ratio: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |ratio, persist, _, cx| {
                        app.update(cx, |app, cx| app.set_diff_split_ratio(ratio, persist, cx))
                            .ok();
                    }
                }),
                on_toggle_markdown_preview: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_markdown_preview(cx))
                            .ok();
                    }
                }),
                on_toggle_full_context: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |state, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_full_context(&state, cx))
                            .ok();
                    }
                }),
                on_set_inline_mode: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |state, mode, _, cx| {
                        app.update(cx, |app, cx| app.set_diff_inline_mode(&state, mode, cx))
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
                on_text_hover: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |pos, _, cx| {
                        app.update(cx, |app, _| app.record_diff_text_hover(pos))
                            .ok();
                    }
                }),
                on_line_click: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |pos, window, cx| {
                        app.update(cx, |app, cx| app.record_diff_line_click(pos, window, cx))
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
                            let Some(snap) =
                                app.update(cx, |app, cx| app.prepare_diff_context_menu(window, cx))
                            else {
                                return menu;
                            };
                            GitHunk::populate_diff_context_menu(
                                app.downgrade(),
                                menu,
                                &snap,
                                window,
                                cx,
                            )
                        }
                    })),
                ),
                on_copy_patch: std::rc::Rc::new(move |patch, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(patch));
                }),
                on_enter_submodule: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |path, _, cx| {
                        app.update(cx, |app, cx| app.enter_submodule(tab_id, path, cx))
                            .ok();
                    }
                }),
                on_resolve_submodule_conflict: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |path, resolution, _, cx| {
                        app.update(cx, |app, cx| {
                            app.resolve_submodule_conflict(path, resolution, cx);
                        })
                        .ok();
                    }
                }),
                on_toggle_viewed: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.toggle_viewed(cx)).ok();
                    }
                }),
                on_stage_selected: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.stage_selected(cx)).ok();
                    }
                }),
                on_select_hunk: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |index, _, cx| {
                        app.update(cx, |app, cx| app.set_active_hunk_index(index, cx))
                            .ok();
                    }
                }),
                on_stage_patch: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |patch, _, cx| {
                        app.update(cx, |app, cx| {
                            app.apply_partial_patch(patch, PartialPatchKind::Stage, cx)
                        })
                        .ok();
                    }
                }),
                on_unstage_patch: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |patch, _, cx| {
                        app.update(cx, |app, cx| {
                            app.apply_partial_patch(patch, PartialPatchKind::Unstage, cx)
                        })
                        .ok();
                    }
                }),
                on_discard_patch: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |patch, window, cx| {
                        app.update(cx, |app, cx| app.confirm_discard_patch(patch, window, cx))
                            .ok();
                    }
                }),
                on_save_resolved: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |path, content, _, cx| {
                        app.update(cx, |app, cx| {
                            app.save_and_stage_resolved_conflict(path, content, cx);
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
        let annotations = comments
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
                let selection = crate::app::review::CommentSelection {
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
        let on_toggle_update_existing: ui::ReviewActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |cx| {
                app.update(cx, |app, cx| app.toggle_update_existing_record(cx))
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
                            let path = Self::persisted_tab_path(tab.read(cx));
                            app.tab_state
                                .workspaces
                                .workspace_for_repo(&path)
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
            reviewed_files: state.reviewed_files,
            total_files: state.total_files,
            can_advance_bookmark: state.can_advance_bookmark,
            bookmark_advance: state.bookmark_advance,
            bookmark_label: state.bookmark_label,
            context_label: state.context_label,
            has_content: state.has_content,
            is_editing_record: state.is_editing_record,
            update_existing_record: state.update_existing_record,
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
                on_toggle_update_existing,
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
        let reviewed_count = tab_ref.reviewed_count();
        let reviewed_paths = tab_ref.viewed_paths();
        let busy = tab_ref.busy.is_some();
        let active_op = tab_ref.active_toolbar_op;
        let working_tree_loading = tab_ref.is_working_tree_loading();
        let can_commit = tab_ref.can_commit();
        let no_verify = tab_ref.no_verify();
        let amend = tab_ref.amend();
        let can_amend = tab_ref.can_amend();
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
            reviewed_paths: Arc::clone(reviewed_paths),
            reviewed_count,
            busy,
            staging_all: active_op == Some(state::ActiveToolbarOperation::StageAll),
            unstaging_all: active_op == Some(state::ActiveToolbarOperation::UnstageAll),
            discarding_all: active_op == Some(state::ActiveToolbarOperation::DiscardAll),
            working_tree_loading,
            tree: self.file_tree_diff.file_tree.clone(),
            view: self.file_tree_diff.file_tree_view,
            expanded_tree_items: &self.file_tree_diff.expanded_tree_items,
        };
        let callbacks = Self::build_changed_files_callbacks(app_weak.clone());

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

        let section_key = self.changed_files_section_cache_key(&tab, in_conflict, cx);
        let unstaged_view = self.file_tree_diff.unstaged_section_view.clone();
        let staged_view = self.file_tree_diff.staged_section_view.clone();
        unstaged_view.update(cx, |view, cx| view.sync(section_key, cx));
        staged_view.update(cx, |view, cx| view.sync(section_key, cx));
        let unstaged_body = unstaged_view
            .cached(gpui_kit::StyleRefinement::default().size_full())
            .into_any_element();
        let staged_body = staged_view
            .cached(gpui_kit::StyleRefinement::default().size_full())
            .into_any_element();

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
                amend,
                can_amend,
                push_after_commit,
                staged,
                busy,
                committing: active_op == Some(state::ActiveToolbarOperation::Commit),
                aborting_merge: active_op == Some(state::ActiveToolbarOperation::AbortMerge),
                collapsed: !commit_expanded,
                merge_in_progress,
            },
            cx.listener(|app, _: &ClickEvent, _, cx| {
                app.toggle_commit_box_collapsed(cx);
            }),
            cx.listener(move |app, checked: &bool, _, cx| {
                app.update_tab(
                    id,
                    |tab, cx| {
                        tab.set_no_verify(*checked);
                        cx.notify();
                    },
                    cx,
                );
            }),
            cx.listener(move |app, checked: &bool, _, cx| {
                app.set_amend(id, *checked, cx);
                cx.notify();
            }),
            cx.listener(move |app, checked: &bool, _, cx| {
                app.update_tab(
                    id,
                    |tab, cx| {
                        tab.set_push_after_commit(*checked);
                        cx.notify();
                    },
                    cx,
                );
            }),
            {
                let app_weak = app_weak.clone();
                std::rc::Rc::new(move |kind, _window, cx| {
                    app_weak
                        .update(cx, |app, cx| app.apply_conventional_commit_preset(kind, cx))
                        .ok();
                })
            },
            cx.listener(|app, _: &ClickEvent, _, cx| app.load_commit_template_into_box(cx)),
            {
                let app_weak = app_weak.clone();
                move |summary, description, window, cx| {
                    app_weak
                        .update(cx, |app, cx| {
                            app.apply_commit_inputs(summary, description, true, window, cx);
                        })
                        .ok();
                }
            },
            cx.listener(|app, _: &ClickEvent, _, cx| app.commit_active(cx)),
            cx.listener(|app, _: &ClickEvent, _, cx| app.abort_merge(cx)),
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

    fn changed_files_section_cache_key(
        &self,
        tab: &Entity<RepoTab>,
        in_conflict: bool,
        cx: &App,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let tab_ref = tab.read(cx);
        tab_ref.id.hash(&mut h);
        tab_ref.active_worktree.hash(&mut h);
        let changes = tab_ref.changes();
        changes.len().hash(&mut h);
        (changes.as_ptr() as usize).hash(&mut h);
        tab_ref.reviewed_count().hash(&mut h);
        let viewed = tab_ref.viewed_paths();
        (Arc::as_ptr(viewed) as usize).hash(&mut h);
        viewed.len().hash(&mut h);
        tab_ref.busy.is_some().hash(&mut h);
        tab_ref.is_working_tree_loading().hash(&mut h);
        in_conflict.hash(&mut h);
        tab_ref
            .snapshot
            .as_ref()
            .map(|s| s.submodules.len())
            .hash(&mut h);
        let ftd = &self.file_tree_diff;
        (Arc::as_ptr(&ftd.changed_files_index) as usize).hash(&mut h);
        ftd.changed_files_index.unstaged_count.hash(&mut h);
        ftd.changed_files_index.staged_count.hash(&mut h);
        ftd.changed_files_index.all_expanded.hash(&mut h);
        std::mem::discriminant(&ftd.file_tree_view).hash(&mut h);
        ftd.tree_expansion_generation.hash(&mut h);
        ftd.expanded_tree_items.len().hash(&mut h);
        let theme = cx.theme();
        std::mem::discriminant(&theme.mode).hash(&mut h);
        theme.colors.primary.h.to_bits().hash(&mut h);
        theme.colors.primary.l.to_bits().hash(&mut h);
        theme.colors.sidebar.l.to_bits().hash(&mut h);
        crate::i18n::current().hash(&mut h);
        current_ui_zoom(cx).to_bits().hash(&mut h);
        h.finish()
    }
}

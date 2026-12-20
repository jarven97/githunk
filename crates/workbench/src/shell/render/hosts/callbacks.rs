use super::*;

impl AppShell {
    pub fn workspace_host_adapter(app: WeakEntity<Self>) -> githunk_ui::WorkspaceHostAdapter {
        githunk_ui::WorkspaceHostAdapter::new(WorkbenchWorkspaceHost { app })
    }

    pub(crate) fn image_view_callbacks(app: WeakEntity<Self>) -> ui::ImageViewCallbacks {
        ui::ImageViewCallbacks {
            on_zoom_in: std::rc::Rc::new({
                let app = app.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_in();
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_zoom_out: std::rc::Rc::new({
                let app = app.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_out();
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_reset: std::rc::Rc::new({
                let app = app.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.reset();
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_wheel_zoom: std::rc::Rc::new({
                let app = app.clone();
                move |delta_y, _, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_by_wheel(delta_y);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_pinch_zoom: std::rc::Rc::new({
                let app = app.clone();
                move |delta, _, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_by_pinch(delta);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_drag_start: std::rc::Rc::new({
                let app = app.clone();
                move |x, y, _, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.start_drag(x, y);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_drag_move: std::rc::Rc::new({
                let app = app.clone();
                move |x, y, _, cx| {
                    app.update(cx, |app, cx| {
                        if app.file_tree_diff.image_view.update_drag(x, y) {
                            cx.notify();
                        }
                    })
                    .ok();
                }
            }),
            on_drag_end: std::rc::Rc::new(move |_, cx| {
                app.update(cx, |app, cx| {
                    if app.file_tree_diff.image_view.end_drag() {
                        cx.notify();
                    }
                })
                .ok();
            }),
        }
    }

    pub(crate) fn prepare_code_search(
        &mut self,
        diff_state: &Entity<DiffState>,
        active_patch: Option<&str>,
        colors: gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> (
        Vec<gpui_kit::component::diff::DiffSpanHighlight>,
        Vec<gpui_kit::component::diff::DiffDecoration>,
        Vec<AnyElement>,
        bool,
    ) {
        let (diff_mode, selected_text, selected_side_hint, fp) = {
            let state = diff_state.read(cx);
            let diff_mode = if self.file_tree_diff.diff_blame_enabled {
                DiffMode::Unified
            } else {
                state.mode()
            };
            let selected_text = state.selected_text(cx);
            let selected_side_hint = state.selected_lines().map(|r| r.side());
            let fp = ui::files_fingerprint_fast(state.files(), active_patch);
            (diff_mode, selected_text, selected_side_hint, fp)
        };
        if self.search_inputs.diff_search.needs_sync(
            fp,
            diff_mode,
            &selected_text,
            selected_side_hint,
        ) {
            let diff_files = diff_state.read(cx).files().to_vec();
            self.search_inputs
                .diff_search
                .sync_for_files(fp, diff_mode, active_patch, &diff_files);
            self.search_inputs.diff_search.sync_selection_text(
                &selected_text,
                selected_side_hint,
                diff_mode,
                &diff_files,
            );
        }
        self.build_code_search_overlays(diff_mode, colors, cx)
    }

    pub fn build_code_search_overlays(
        &mut self,
        diff_mode: DiffMode,
        colors: gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> (
        Vec<gpui_kit::component::diff::DiffSpanHighlight>,
        Vec<gpui_kit::component::diff::DiffDecoration>,
        Vec<AnyElement>,
        bool,
    ) {
        let (spans, decos) = self.search_inputs.diff_search.build_highlights(colors);
        let (has_left, has_right) = self.search_inputs.diff_search.available_sides();
        let app_weak = cx.weak_entity();
        let overlays = ui::render_diff_search_overlays(
            ui::DiffSearchOverlayProps {
                split_mode: diff_mode == DiffMode::Split,
                has_left,
                has_right,
                left: ui::DiffSearchPaneProps {
                    open: self.search_inputs.diff_search.left.open,
                    input: self.search_inputs.diff_search_left_input.clone(),
                    options: self.search_inputs.diff_search.left.options,
                    match_count: self.search_inputs.diff_search.left.matches.len(),
                    active_index: self.search_inputs.diff_search.left.active_index,
                    regex_error: self.search_inputs.diff_search.left.regex_error.clone(),
                },
                right: ui::DiffSearchPaneProps {
                    open: self.search_inputs.diff_search.right.open,
                    input: self.search_inputs.diff_search_right_input.clone(),
                    options: self.search_inputs.diff_search.right.options,
                    match_count: self.search_inputs.diff_search.right.matches.len(),
                    active_index: self.search_inputs.diff_search.right.active_index,
                    regex_error: self.search_inputs.diff_search.right.regex_error.clone(),
                },
            },
            ui::DiffSearchBarCallbacks {
                on_toggle_case_sensitive: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search_case(side, cx))
                            .ok();
                    }
                }),
                on_toggle_whole_word: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search_word(side, cx))
                            .ok();
                    }
                }),
                on_toggle_regex: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search_regex(side, cx))
                            .ok();
                    }
                }),
                on_step: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, forward, _, cx| {
                        app.update(cx, |app, cx| app.step_diff_search_side(side, forward, cx))
                            .ok();
                    }
                }),
                on_close: std::rc::Rc::new(move |side, window, cx| {
                    app_weak
                        .update(cx, |app, cx| app.close_diff_search_side(side, window, cx))
                        .ok();
                }),
            },
            colors,
        );
        (
            spans,
            decos,
            overlays,
            self.search_inputs.diff_search.is_any_open(),
        )
    }

    pub(crate) fn code_pointer_callbacks(
        app_weak: gpui_kit::WeakEntity<Self>,
        on_context_menu: Option<ui::DiffCodeContextMenuCallback>,
    ) -> ui::CodePointerCallbacks {
        ui::CodePointerCallbacks {
            on_line_hover: std::rc::Rc::new({
                let app = app_weak.clone();
                move |pos, _, cx| {
                    let pos = pos.cloned();
                    app.update(cx, |app, _| app.record_diff_line_hover(pos.as_ref()))
                        .ok();
                }
            }),
            on_hover_exit: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, _| app.clear_hovered_code_line()).ok();
                }
            }),
            on_mouse_down: std::rc::Rc::new({
                let app = app_weak.clone();
                move |shift, _, cx| {
                    app.update(cx, |app, _| app.begin_code_text_drag(shift))
                        .ok();
                }
            }),
            on_mouse_up: std::rc::Rc::new(move |released_inside, window, cx| {
                app_weak
                    .update(cx, |app, cx| {
                        app.end_code_text_drag(released_inside, window, cx)
                    })
                    .ok();
            }),
            on_context_menu,
        }
    }
}

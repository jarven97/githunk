use super::*;

impl AppShell {
    pub fn workspace_host_adapter(app: WeakEntity<Self>) -> githunk_ui::WorkspaceHostAdapter {
        githunk_ui::WorkspaceHostAdapter::new(WorkbenchWorkspaceHost { app })
    }

    pub(crate) fn prepare_code_search(
        &mut self,
        diff_state: &Entity<DiffState>,
        active_patch: Option<&str>,
        colors: gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> (
        Vec<githunk_plugin_api::DiffSpanHighlight>,
        Vec<githunk_plugin_api::DiffDecoration>,
        Vec<AnyElement>,
        bool,
        String,
    ) {
        let (diff_mode, needs_sync, selected_side_hint, fp, selected_text) = {
            let state = diff_state.read(cx);
            let diff_mode = if self.file_tree_diff.diff_blame_enabled {
                DiffMode::Unified
            } else {
                state.mode()
            };
            let selected_side_hint = state.selected_lines().map(|r| r.side());
            let fp = ui::files_fingerprint_fast(state.files(), active_patch);
            let (needs_sync, selected_text) = state.with_selected_text(|text| {
                let needs_sync = self.search_inputs.diff_search.needs_sync(
                    fp,
                    diff_mode,
                    text,
                    selected_side_hint,
                );
                let owned = if needs_sync || (selected_side_hint.is_none() && !text.is_empty()) {
                    text.to_owned()
                } else {
                    String::new()
                };
                (needs_sync, owned)
            });
            (diff_mode, needs_sync, selected_side_hint, fp, selected_text)
        };
        if needs_sync {
            let diff_files = diff_state.read(cx).files();
            self.search_inputs
                .diff_search
                .sync_for_files(fp, diff_mode, active_patch, diff_files);
            self.search_inputs.diff_search.sync_selection_text(
                &selected_text,
                selected_side_hint,
                diff_mode,
                diff_files,
            );
        }
        let (spans, decos, overlays, open) = self.build_code_search_overlays(diff_mode, colors, cx);
        (spans, decos, overlays, open, selected_text)
    }

    pub fn build_code_search_overlays(
        &mut self,
        diff_mode: DiffMode,
        colors: gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> (
        Vec<githunk_plugin_api::DiffSpanHighlight>,
        Vec<githunk_plugin_api::DiffDecoration>,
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

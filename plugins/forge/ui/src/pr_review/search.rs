use std::rc::Rc;

use githunk_diff::{
    DiffDecoration, DiffSearchBarCallbacks, DiffSearchOverlayProps, DiffSearchPaneProps, DiffSide,
    DiffSpanHighlight, files_fingerprint_fast, render_diff_search_overlays,
};
use gpui_kit::component::ThemeColor;
use gpui_kit::component::input::InputState;
use gpui_kit::{AnyElement, App, Context, Entity, Window};

use super::state::PrReviewWorkspaceView;

fn focus_and_select_all_input(
    input: Entity<InputState>,
    window: &mut Window,
    cx: &mut Context<PrReviewWorkspaceView>,
) {
    input.update(cx, |input, cx| {
        input.focus(window, cx);
        if !input.value().is_empty() {
            input.select_all(window, cx);
        }
    });
    let input_for_select = input.clone();
    cx.defer_in(window, move |_, window, cx| {
        input_for_select.update(cx, |input, cx| {
            input.focus(window, cx);
            if !input.value().is_empty() {
                input.select_all(window, cx);
            }
        });
    });
}

impl PrReviewWorkspaceView {
    pub(super) fn sync_search_for_current_diff(&mut self, cx: &App) {
        let ds = self.diff_state.read(cx);
        let mode = ds.mode();
        let files = ds.files();
        let fp = files_fingerprint_fast(files, None);
        self.diff_search.sync_for_files(fp, mode, None, files);
    }

    pub(super) fn open_or_toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.diff_search.is_any_open() {
            self.diff_search.left.open = false;
            self.diff_search.right.open = false;
            self.diff_state.update(cx, |ds, cx| {
                ds.focus_handle().focus(window, cx);
            });
            cx.notify();
            return;
        }
        self.sync_search_for_current_diff(cx);
        let (mode, files) = {
            let ds = self.diff_state.read(cx);
            (ds.mode(), ds.files().to_vec())
        };
        let target_side = self
            .diff_search
            .resolve_target_side(self.diff_search.active_side, mode);
        self.diff_search.active_side = target_side;
        self.diff_search.side_state_mut(target_side).open = true;
        self.diff_search
            .recompute_search_side(target_side, mode, &files);
        if let Some(pos) = self
            .diff_search
            .side_state(target_side)
            .active_match_position()
        {
            self.diff_search.viewport_anchor_line = Some(pos.line());
            self.diff_state.update(cx, |ds, cx| {
                ds.scroll_to_line_if_needed(pos, cx);
            });
        }
        let target_input = match target_side {
            DiffSide::Original => self.search_left_input.clone(),
            DiffSide::Modified => self.search_right_input.clone(),
        };
        focus_and_select_all_input(target_input, window, cx);
        cx.notify();
    }

    pub(super) fn close_search(&mut self, side: DiffSide, cx: &mut Context<Self>) {
        self.diff_search.side_state_mut(side).open = false;
        cx.notify();
    }

    pub(super) fn handle_search_input_change(
        &mut self,
        side: DiffSide,
        query: String,
        cx: &mut Context<Self>,
    ) {
        self.sync_search_for_current_diff(cx);
        let (mode, files) = {
            let ds = self.diff_state.read(cx);
            (ds.mode(), ds.files().to_vec())
        };
        self.diff_search.active_side = side;
        self.diff_search.side_state_mut(side).query = query;
        self.diff_search.recompute_search_side(side, mode, &files);
        if let Some(pos) = self.diff_search.side_state(side).active_match_position() {
            self.diff_search.viewport_anchor_line = Some(pos.line());
            self.diff_state.update(cx, |ds, cx| {
                ds.scroll_to_line_if_needed(pos, cx);
            });
        }
        cx.notify();
    }

    pub(super) fn step_search(&mut self, side: DiffSide, forward: bool, cx: &mut Context<Self>) {
        if let Some(pos) = self.diff_search.step_search_side(side, forward) {
            self.diff_search.viewport_anchor_line = Some(pos.line());
            self.diff_state.update(cx, |ds, cx| {
                ds.scroll_to_line_if_needed(pos, cx);
            });
        }
        cx.notify();
    }

    pub(super) fn toggle_search_case_sensitive(&mut self, side: DiffSide, cx: &mut Context<Self>) {
        let state = self.diff_search.side_state_mut(side);
        state.options.case_sensitive = !state.options.case_sensitive;
        let (mode, files) = {
            let ds = self.diff_state.read(cx);
            (ds.mode(), ds.files().to_vec())
        };
        self.diff_search.recompute_search_side(side, mode, &files);
        cx.notify();
    }

    pub(super) fn toggle_search_whole_word(&mut self, side: DiffSide, cx: &mut Context<Self>) {
        let state = self.diff_search.side_state_mut(side);
        state.options.whole_word = !state.options.whole_word;
        let (mode, files) = {
            let ds = self.diff_state.read(cx);
            (ds.mode(), ds.files().to_vec())
        };
        self.diff_search.recompute_search_side(side, mode, &files);
        cx.notify();
    }

    pub(super) fn toggle_search_regex(&mut self, side: DiffSide, cx: &mut Context<Self>) {
        let state = self.diff_search.side_state_mut(side);
        state.options.regex = !state.options.regex;
        let (mode, files) = {
            let ds = self.diff_state.read(cx);
            (ds.mode(), ds.files().to_vec())
        };
        self.diff_search.recompute_search_side(side, mode, &files);
        cx.notify();
    }

    pub(super) fn build_search_layer(
        &mut self,
        colors: ThemeColor,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<DiffSpanHighlight>, Vec<DiffDecoration>) {
        self.sync_search_for_current_diff(cx);
        let split_mode = self.diff_state.read(cx).mode() == githunk_diff::DiffMode::Split;
        let (has_left, has_right) = self.diff_search.available_sides();
        let (spans, decorations) = self.diff_search.build_highlights(colors);
        let weak_case = cx.weak_entity();
        let weak_word = cx.weak_entity();
        let weak_regex = cx.weak_entity();
        let weak_step = cx.weak_entity();
        let weak_close = cx.weak_entity();

        let overlays = render_diff_search_overlays(
            DiffSearchOverlayProps {
                split_mode,
                has_left,
                has_right,
                left: DiffSearchPaneProps {
                    open: self.diff_search.left.open,
                    input: self.search_left_input.clone(),
                    options: self.diff_search.left.options,
                    match_count: self.diff_search.left.matches.len(),
                    active_index: self.diff_search.left.active_index,
                    regex_error: self.diff_search.left.regex_error.clone(),
                },
                right: DiffSearchPaneProps {
                    open: self.diff_search.right.open,
                    input: self.search_right_input.clone(),
                    options: self.diff_search.right.options,
                    match_count: self.diff_search.right.matches.len(),
                    active_index: self.diff_search.right.active_index,
                    regex_error: self.diff_search.right.regex_error.clone(),
                },
            },
            DiffSearchBarCallbacks {
                on_toggle_case_sensitive: Rc::new(move |side, _, cx| {
                    let _ = weak_case.update(cx, |v, cx| v.toggle_search_case_sensitive(side, cx));
                }),
                on_toggle_whole_word: Rc::new(move |side, _, cx| {
                    let _ = weak_word.update(cx, |v, cx| v.toggle_search_whole_word(side, cx));
                }),
                on_toggle_regex: Rc::new(move |side, _, cx| {
                    let _ = weak_regex.update(cx, |v, cx| v.toggle_search_regex(side, cx));
                }),
                on_step: Rc::new(move |side, forward, _, cx| {
                    let _ = weak_step.update(cx, |v, cx| v.step_search(side, forward, cx));
                }),
                on_close: Rc::new(move |side, _, cx| {
                    let _ = weak_close.update(cx, |v, cx| v.close_search(side, cx));
                }),
            },
            colors,
        );

        (overlays, spans, decorations)
    }
}

use githunk_diff::{DiffSide, NativeDiffState as DiffState};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::shell_ui as ui;

use super::model::{DetachedDiffMode, ScratchViewState};
use super::window_view::DetachedDiffWindowView;

impl DetachedDiffWindowView {
    pub fn active_diff_state_entity(&self) -> Option<&Entity<DiffState>> {
        match self.mode {
            DetachedDiffMode::Repository => Some(&self.repo_diff_state),
            DetachedDiffMode::Scratch => {
                (self.active_session().view_state == ScratchViewState::Diff)
                    .then_some(&self.scratch_diff_state)
            }
        }
    }

    pub fn active_patch_str(&self) -> &str {
        match self.mode {
            DetachedDiffMode::Repository => self.repo_rendered_patch.as_str(),
            DetachedDiffMode::Scratch => self.active_session().diff_patch.as_str(),
        }
    }

    pub fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_diff_state_entity().is_none() {
            return;
        }
        if self.search_open {
            self.close_search(window, cx);
        } else {
            self.search_open = true;
            self.search_state.active_side = DiffSide::Modified;
            self.search_state.right.open = true;
            let focus = self.search_input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            let query = self.search_input.read(cx).value().to_string();
            self.set_search_query(query, cx);
            cx.notify();
        }
    }

    pub fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search_open {
            return;
        }
        self.search_open = false;
        self.search_state.left.open = false;
        self.search_state.right.open = false;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub fn set_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.search_state.right.query = query;
        self.search_state.right.active_index = None;
        self.recompute_local_search(cx);
    }

    pub fn step_search(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(pos) = self
            .search_state
            .step_search_side(DiffSide::Modified, forward)
            && let Some(state) = self.active_diff_state_entity().cloned()
        {
            state.update(cx, |s, cx| s.scroll_to_line_if_needed(pos, cx));
        }
        cx.notify();
    }

    fn recompute_local_search(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.active_diff_state_entity().cloned() else {
            return;
        };
        let patch = self.active_patch_str().to_owned();
        {
            let diff_ref = state.read(cx);
            let mode = diff_ref.mode();
            let files = diff_ref.files();
            let fp = ui::files_fingerprint_fast(files, Some(patch.as_str()));
            self.search_state
                .sync_for_files(fp, mode, Some(patch.as_str()), files);
            self.search_state.recompute_search_side_anchored(
                DiffSide::Modified,
                mode,
                files,
                |pos| diff_ref.is_position_at_or_after_viewport_top(pos),
            );
        }
        if let Some(pos) = self
            .search_state
            .side_state(DiffSide::Modified)
            .active_match_position()
        {
            state.update(cx, |s, cx| s.scroll_to_line_if_needed(pos, cx));
        }
        cx.notify();
    }

    pub(super) fn build_local_search_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.search_open {
            return None;
        }
        let colors = cx.theme().colors;
        let side_state = self.search_state.side_state(DiffSide::Modified);
        let count_label = if side_state.query.is_empty() {
            String::new()
        } else if side_state.matches.is_empty() {
            "0/0".to_owned()
        } else {
            format!(
                "{}/{}",
                side_state.active_index.unwrap_or(0) + 1,
                side_state.matches.len()
            )
        };
        let prev_label = t!("diff.prev_match").to_string();
        let next_label = t!("diff.next_match").to_string();
        let close_label = t!("common.close").to_string();
        Some(
            div()
                .id("detached-diff-search-bar")
                .absolute()
                .top_2()
                .right_3()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(colors.border)
                .bg(colors.popover)
                .shadow_md()
                .child(
                    div()
                        .w(px(200.0))
                        .child(gpui_kit::component::input::Input::new(&self.search_input)),
                )
                .when(!count_label.is_empty(), |el| {
                    el.child(
                        div()
                            .px_1()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(count_label),
                    )
                })
                .child(
                    Button::new("detached-search-prev")
                        .icon(Icon::new(AssetIconName::ChevronUp))
                        .ghost()
                        .xsmall()
                        .tooltip(prev_label.clone())
                        .accessibility_label(prev_label)
                        .on_click(cx.listener(|view, _, _, cx| view.step_search(false, cx))),
                )
                .child(
                    Button::new("detached-search-next")
                        .icon(Icon::new(AssetIconName::ChevronDown))
                        .ghost()
                        .xsmall()
                        .tooltip(next_label.clone())
                        .accessibility_label(next_label)
                        .on_click(cx.listener(|view, _, _, cx| view.step_search(true, cx))),
                )
                .child(
                    Button::new("detached-search-close")
                        .icon(Icon::new(AssetIconName::X))
                        .ghost()
                        .xsmall()
                        .tooltip(close_label.clone())
                        .accessibility_label(close_label)
                        .on_click(cx.listener(|view, _, window, cx| view.close_search(window, cx))),
                )
                .into_any_element(),
        )
    }
}

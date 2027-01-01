use githunk_diff::{DiffSide, NativeDiffState as DiffState};
use githunk_plugin_api::{DiffDecoration, DiffSpanHighlight};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::shell_ui as ui;

/// Self-contained local Diff search controller shared by both
/// `DetachedRepoDiffWindowView` and `ScratchCompareWindowView`.
pub struct LocalDiffSearch {
    pub input: Entity<InputState>,
    pub state: ui::DiffSearchState,
    pub open: bool,
}

impl LocalDiffSearch {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("diff.search_placeholder").to_string())
                .clean_on_escape()
        });
        Self {
            input,
            state: ui::DiffSearchState::default(),
            open: false,
        }
    }

    pub fn subscribe<V: 'static>(
        &self,
        cx: &mut Context<V>,
        on_change: impl Fn(&mut V, String, &mut Context<V>) + 'static,
        on_enter: impl Fn(&mut V, &mut Context<V>) + 'static,
    ) -> Subscription {
        cx.subscribe(&self.input, move |view, input, event: &InputEvent, cx| {
            match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().to_string();
                    on_change(view, query, cx);
                }
                InputEvent::PressEnter { .. } => {
                    on_enter(view, cx);
                }
                _ => {}
            }
        })
    }

    pub fn toggle(
        &mut self,
        diff_state: &Entity<DiffState>,
        patch: &str,
        fallback_focus: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.open {
            self.close(fallback_focus, window, cx);
        } else {
            self.open = true;
            self.state.active_side = DiffSide::Modified;
            self.state.right.open = true;
            let focus = self.input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            let query = self.input.read(cx).value().to_string();
            self.set_query(query, diff_state, patch, cx);
        }
    }

    pub fn close(&mut self, fallback_focus: &FocusHandle, window: &mut Window, cx: &mut App) {
        if !self.open {
            return;
        }
        self.open = false;
        self.state.left.open = false;
        self.state.right.open = false;
        window.focus(fallback_focus, cx);
    }

    pub fn set_query(
        &mut self,
        query: String,
        diff_state: &Entity<DiffState>,
        patch: &str,
        cx: &mut App,
    ) {
        self.state.right.query = query;
        self.state.right.active_index = None;
        self.recompute(diff_state, patch, cx);
    }

    pub fn step(&mut self, forward: bool, diff_state: &Entity<DiffState>, cx: &mut App) {
        if let Some(pos) = self.state.step_search_side(DiffSide::Modified, forward) {
            diff_state.update(cx, |s, cx| s.scroll_to_line_if_needed(pos, cx));
        }
    }

    pub fn recompute(&mut self, diff_state: &Entity<DiffState>, patch: &str, cx: &mut App) {
        {
            let diff_ref = diff_state.read(cx);
            let mode = diff_ref.mode();
            let files = diff_ref.files();
            let fp = ui::files_fingerprint_fast(files, Some(patch));
            self.state.sync_for_files(fp, mode, Some(patch), files);
            self.state.recompute_search_side_anchored(
                DiffSide::Modified,
                mode,
                files,
                |pos| diff_ref.is_position_at_or_after_viewport_top(pos),
            );
        }
        if let Some(pos) = self
            .state
            .side_state(DiffSide::Modified)
            .active_match_position()
        {
            diff_state.update(cx, |s, cx| s.scroll_to_line_if_needed(pos, cx));
        }
    }

    pub fn build_highlights(
        &mut self,
        colors: ThemeColor,
    ) -> (Vec<DiffSpanHighlight>, Vec<DiffDecoration>) {
        if !self.open {
            return (Vec::new(), Vec::new());
        }
        self.state.build_highlights(colors)
    }

    pub fn render_overlay<V: 'static>(
        &self,
        id_prefix: &'static str,
        cx: &mut Context<V>,
        on_prev: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
        on_next: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
        on_close: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Option<AnyElement> {
        if !self.open {
            return None;
        }
        let colors = cx.theme().colors;
        let side_state = self.state.side_state(DiffSide::Modified);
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
                .id(format!("{id_prefix}-search-bar"))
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
                .child(div().w(px(210.0)).child(Input::new(&self.input)))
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
                    Button::new(format!("{id_prefix}-search-prev"))
                        .icon(Icon::new(AssetIconName::ChevronUp))
                        .ghost()
                        .xsmall()
                        .tooltip(prev_label.clone())
                        .accessibility_label(prev_label)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            on_prev(view, window, cx);
                        })),
                )
                .child(
                    Button::new(format!("{id_prefix}-search-next"))
                        .icon(Icon::new(AssetIconName::ChevronDown))
                        .ghost()
                        .xsmall()
                        .tooltip(next_label.clone())
                        .accessibility_label(next_label)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            on_next(view, window, cx);
                        })),
                )
                .child(
                    Button::new(format!("{id_prefix}-search-close"))
                        .icon(Icon::new(AssetIconName::X))
                        .ghost()
                        .xsmall()
                        .tooltip(close_label.clone())
                        .accessibility_label(close_label)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            on_close(view, window, cx);
                        })),
                )
                .into_any_element(),
        )
    }
}

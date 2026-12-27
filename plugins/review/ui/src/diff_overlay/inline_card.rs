use std::rc::Rc;

use crate::{DiffPopoverMode, ReviewAnnotationData, ReviewOverlayContext};
use githunk_plugin_api::DiffLinePosition;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::TextareaState;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, EntityId, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    Subscription, Window, div,
};

use super::popover::{render_review_compose_popover_body, render_review_view_popover_body};

/// Snapshot of data rendered by [`ReviewInlineCardView`].
pub struct ReviewInlineCardState {
    pub pos: DiffLinePosition,
    pub comments: Vec<ReviewAnnotationData>,
    pub mode: DiffPopoverMode,
    pub overlay_ctx: Rc<ReviewOverlayContext>,
}

/// Self-contained focusable GPUI view for an open inline review comment card.
///
/// Owning its own [`FocusHandle`], `Escape` key interception, and `TextareaState`
/// observation keeps keyboard focus, dismissal, and composer redraws entirely
/// inside the review plugin without host-to-plugin overlay polling hooks.
pub struct ReviewInlineCardView {
    focus_handle: FocusHandle,
    state: Option<ReviewInlineCardState>,
    comment_input_obs: Option<(EntityId, Subscription)>,
}

impl ReviewInlineCardView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            state: None,
            comment_input_obs: None,
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn sync(
        &mut self,
        state: ReviewInlineCardState,
        comment_input: Option<Entity<TextareaState>>,
        cx: &mut Context<Self>,
    ) {
        self.state = Some(state);
        let next_id = comment_input.as_ref().map(Entity::entity_id);
        if self.comment_input_obs.as_ref().map(|(id, _)| *id) != next_id {
            self.comment_input_obs = comment_input.map(|entity| {
                let id = entity.entity_id();
                let sub = cx.observe(&entity, |_, _, cx| cx.notify());
                (id, sub)
            });
        }
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.state.is_some() || self.comment_input_obs.is_some() {
            self.state = None;
            self.comment_input_obs = None;
            cx.notify();
        }
    }
}

impl Focusable for ReviewInlineCardView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ReviewInlineCardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(state) = self.state.as_ref() else {
            return div().track_focus(&self.focus_handle).into_any_element();
        };

        let mode = state.mode;
        let pos = state.pos.clone();
        let on_toggle_popover = Rc::clone(&state.overlay_ctx.on_toggle_popover);
        let on_cancel_comment = Rc::clone(&state.overlay_ctx.on_cancel_comment);
        let focus_handle = self.focus_handle.clone();
        let click_focus_handle = self.focus_handle.clone();

        let card = render_review_inline_card(
            &state.pos,
            &state.comments,
            state.mode,
            &state.overlay_ctx,
            window,
            cx,
        );

        div()
            .w_full()
            .track_focus(&self.focus_handle)
            .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                let is_plain_escape = event.keystroke.key.eq_ignore_ascii_case("escape")
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.alt
                    && !event.keystroke.modifiers.shift
                    && !event.keystroke.modifiers.platform;
                if !is_plain_escape {
                    return;
                }
                match mode {
                    DiffPopoverMode::View => {
                        (on_toggle_popover)(pos.clone(), false, window, cx);
                        cx.stop_propagation();
                    }
                    DiffPopoverMode::Compose if focus_handle.is_focused(window) => {
                        (on_cancel_comment)(window, cx);
                        cx.stop_propagation();
                    }
                    DiffPopoverMode::Compose => {}
                }
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if mode == DiffPopoverMode::View {
                    click_focus_handle.focus(window, cx);
                }
                cx.stop_propagation();
            })
            .child(card)
            .into_any_element()
    }
}

/// Renders an open review comment thread or composer as a full-width,
/// variable-height inline card anchored beneath a diff or blame line.
pub fn render_review_inline_card(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    mode: DiffPopoverMode,
    overlay_ctx: &Rc<ReviewOverlayContext>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let accent = if mode == DiffPopoverMode::Compose {
        overlay_ctx
            .composer
            .as_ref()
            .map(|c| {
                if c.resolved {
                    colors.muted_foreground
                } else {
                    colors.primary
                }
            })
            .unwrap_or(colors.primary)
    } else if comments.iter().any(|c| !c.resolved) {
        colors.primary
    } else {
        colors.muted_foreground
    };

    let body = if mode == DiffPopoverMode::Compose
        && let Some(composer) = overlay_ctx.composer.as_ref()
    {
        render_review_compose_popover_body(pos, composer, overlay_ctx, colors, window, cx)
    } else {
        render_review_view_popover_body(pos, comments, overlay_ctx, colors, window, cx)
    };

    let body_wrap = if mode == DiffPopoverMode::Compose {
        div().flex_1().min_w_0().child(body)
    } else {
        div().flex_1().min_w_0().p_2p5().child(body)
    };

    div()
        .w_full()
        .my_1()
        .flex()
        .items_stretch()
        .overflow_hidden()
        .rounded_md()
        .bg(colors.popover)
        .border_1()
        .border_color(colors.border)
        .child(div().w(gpui_kit::px(3.0)).flex_shrink_0().bg(accent))
        .child(body_wrap)
        .into_any_element()
}

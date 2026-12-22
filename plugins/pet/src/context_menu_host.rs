//! Shared main-window overlay hosting the pet's right-click `PopupMenu` when
//! triggered from an independent floating window (desktop) or DOM Canvas 2D
//! overlay (web).

use gpui_kit::base::POPUP_PRIORITY;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{
    Anchor, Context, DismissEvent, Entity, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, Render, Styled, Subscription, Window, anchored, deferred, div,
    px,
};

use crate::{PetController, build_pet_context_menu};

/// Lightweight main-window overlay hosting the pet's right-click `PopupMenu`.
///
/// Renders an empty hidden element with zero redraws until the user
/// right-clicks the pet, then dismisses cleanly back to idle.
pub struct PetContextMenuHost {
    controller: Entity<PetController>,
    active_menu: Option<(Point<Pixels>, Anchor, Entity<PopupMenu>)>,
    _dismiss_sub: Option<Subscription>,
}

impl PetContextMenuHost {
    pub fn new(controller: Entity<PetController>) -> Self {
        Self {
            controller,
            active_menu: None,
            _dismiss_sub: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.active_menu.is_some()
    }

    pub fn open_at(
        &mut self,
        position: Point<Pixels>,
        anchor: Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let controller_weak = self.controller.downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            build_pet_context_menu(menu, controller_weak.clone(), window, cx)
        });
        if menu.read(cx).is_empty() {
            return;
        }
        menu.focus_handle(cx).focus(window, cx);
        let sub = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.active_menu = None;
            this._dismiss_sub = None;
            cx.notify();
        });
        self.active_menu = Some((position, anchor, menu));
        self._dismiss_sub = Some(sub);
        cx.notify();
    }
}

impl Render for PetContextMenuHost {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Some((position, anchor, menu)) = self.active_menu.clone() else {
            return div().hidden().into_any_element();
        };
        deferred(
            anchored().child(
                div()
                    .w(window.bounds().size.width)
                    .h(window.bounds().size.height)
                    .on_scroll(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        anchored()
                            .position(position)
                            .snap_to_window_with_margin(px(8.))
                            .anchor(anchor)
                            .child(menu),
                    ),
            ),
        )
        .with_priority(POPUP_PRIORITY)
        .into_any_element()
    }
}

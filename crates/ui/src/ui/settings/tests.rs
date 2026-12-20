use gpui_kit::component::switch::Switch;
/// Wraps a `Switch` inside a horizontal row so `v_flex()`'s default
/// `align-items: stretch` does not expand the switch's hit target across the
/// trailing whitespace of the row.
#[cfg(all(test, not(target_family = "wasm")))]
fn switch_row(switch: Switch) -> impl IntoElement {
    h_flex().w_full().items_center().child(switch)
}

use super::*;
use gpui_kit::{Context, MouseButton, Window, point, px};
use std::cell::Cell;
use std::rc::Rc;

struct SwitchRowTestView {
    checked: Rc<Cell<bool>>,
}

impl gpui_kit::Render for SwitchRowTestView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let checked_cell = Rc::clone(&self.checked);
        let is_checked = self.checked.get();
        v_flex().w(px(600.0)).p_2().child(switch_row(
            Switch::new("test-settings-switch")
                .checked(is_checked)
                .label("Enable")
                .on_click(move |next, _, _| {
                    checked_cell.set(*next);
                }),
        ))
    }
}

#[gpui_kit::test]
fn clicking_trailing_row_whitespace_does_not_toggle_switch(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let checked = Rc::new(Cell::new(false));
    let checked_view = Rc::clone(&checked);
    let (_view, cx) = cx.add_window_view(|_, _| SwitchRowTestView {
        checked: checked_view,
    });
    cx.run_until_parked();

    // Click far to the right in the trailing whitespace of the 600px row.
    cx.simulate_click(point(px(540.0), px(18.0)), gpui_kit::Modifiers::none());
    cx.run_until_parked();
    assert!(
        !checked.get(),
        "clicking empty row whitespace must not toggle the switch"
    );

    // Click directly on the switch track at the left side of the row.
    cx.simulate_mouse_down(
        point(px(20.0), px(18.0)),
        MouseButton::Left,
        gpui_kit::Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(px(20.0), px(18.0)),
        MouseButton::Left,
        gpui_kit::Modifiers::none(),
    );
    cx.run_until_parked();
    assert!(
        checked.get(),
        "clicking the switch itself must toggle its checked state"
    );
}

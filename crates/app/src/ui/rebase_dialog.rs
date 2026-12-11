use std::collections::HashMap;
use std::rc::Rc;

use githunk_git_core::{RebaseAction, RebasePlanItem};
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Disableable, Icon};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Window, div, px, rems};

pub(crate) type RebaseSubmitCallback = Rc<dyn Fn(String, Vec<RebasePlanItem>, &mut App)>;

struct RebaseWorkbenchState {
    items: Vec<RebasePlanItem>,
    message_inputs: HashMap<String, Entity<InputState>>,
}

impl RebaseWorkbenchState {
    fn new(items: Vec<RebasePlanItem>, window: &mut Window, cx: &mut App) -> Self {
        let mut message_inputs = HashMap::new();
        for item in &items {
            let summary = item.summary.clone();
            let input = cx.new(|cx| {
                let mut state = InputState::new(window, cx)
                    .placeholder(crate::t!("rebase.new_message_placeholder").to_string());
                state.set_value(summary, window, cx);
                state
            });
            message_inputs.insert(item.oid.clone(), input);
        }
        Self {
            items,
            message_inputs,
        }
    }

    fn move_item(&mut self, index: usize, delta: isize) {
        let target = index as isize + delta;
        if target < 0 || target >= self.items.len() as isize {
            return;
        }
        self.items.swap(index, target as usize);
        // The oldest (first) commit cannot be squash/fixup because there is no
        // preceding commit in the plan to fold into.
        if let Some(first) = self.items.first_mut()
            && matches!(first.action, RebaseAction::Squash | RebaseAction::Fixup)
        {
            first.action = RebaseAction::Pick;
        }
    }

    fn set_action(&mut self, index: usize, action: RebaseAction) {
        if index == 0 && matches!(action, RebaseAction::Squash | RebaseAction::Fixup) {
            return;
        }
        if let Some(item) = self.items.get_mut(index) {
            item.action = action;
        }
    }

    fn build_plan(&self, cx: &App) -> Vec<RebasePlanItem> {
        self.items
            .iter()
            .map(|item| {
                let mut cloned = item.clone();
                if matches!(cloned.action, RebaseAction::Reword | RebaseAction::Squash)
                    && let Some(input) = self.message_inputs.get(&cloned.oid)
                {
                    let val = input.read(cx).value().trim().to_string();
                    cloned.new_message = (!val.is_empty()).then_some(val);
                } else {
                    cloned.new_message = None;
                }
                cloned
            })
            .collect()
    }
}

pub(crate) fn open_interactive_rebase_dialog(
    base_oid: String,
    items: Vec<RebasePlanItem>,
    on_submit: RebaseSubmitCallback,
    window: &mut Window,
    cx: &mut App,
) {
    let state = cx.new(|cx| RebaseWorkbenchState::new(items, window, cx));
    let short_base = if base_oid.len() > 8 {
        base_oid[..8].to_owned()
    } else {
        base_oid.clone()
    };
    let submit_state = state.clone();
    let submit_base = base_oid;
    window.open_dialog(cx, move |dialog, window, cx| {
        let colors = cx.theme().colors;
        let snapshot = state.read(cx).items.clone();
        let inputs = state.read(cx).message_inputs.clone();
        let total = snapshot.len();
        let state_for_rows = state.clone();
        let submit_state = submit_state.clone();
        let submit_base = submit_base.clone();
        let on_submit = on_submit.clone();

        dialog
            .title(crate::t!("rebase.title", base = short_base).to_string())
            .child(
                div()
                    .debug_selector(|| "interactive-rebase-dialog".into())
                    .w(rems(46.).to_pixels(window.rem_size()))
                    .max_h(px(460.0))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(crate::t!("rebase.description", count = total).to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .max_h(px(380.0))
                            .overflow_y_scrollbar()
                            .rounded_md()
                            .border_1()
                            .border_color(colors.border)
                            .bg(colors.background)
                            .flex()
                            .flex_col()
                            .children(snapshot.into_iter().enumerate().map(|(ix, item)| {
                                let state_up = state_for_rows.clone();
                                let state_down = state_for_rows.clone();
                                let needs_msg = matches!(
                                    item.action,
                                    RebaseAction::Reword | RebaseAction::Squash
                                );
                                let is_drop = item.action == RebaseAction::Drop;
                                let msg_input = inputs.get(&item.oid).cloned();
                                let actions: [(&str, RebaseAction); 5] = [
                                    ("pick", RebaseAction::Pick),
                                    ("reword", RebaseAction::Reword),
                                    ("squash", RebaseAction::Squash),
                                    ("fixup", RebaseAction::Fixup),
                                    ("drop", RebaseAction::Drop),
                                ];
                                div()
                                    .id(("rebase-row", ix))
                                    .px_2p5()
                                    .py_2()
                                    .border_b_1()
                                    .border_color(colors.border.opacity(0.6))
                                    .bg(if is_drop {
                                        colors.danger.opacity(0.06)
                                    } else {
                                        colors.background
                                    })
                                    .flex()
                                    .flex_col()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                Button::new(("rebase-up", ix))
                                                    .icon(Icon::new(IconName::ChevronUp).size_3())
                                                    .ghost()
                                                    .compact()
                                                    .disabled(ix == 0)
                                                    .on_click(move |_, _, cx| {
                                                        state_up.update(cx, |s, cx| {
                                                            s.move_item(ix, -1);
                                                            cx.notify();
                                                        });
                                                    }),
                                            )
                                            .child(
                                                Button::new(("rebase-down", ix))
                                                    .icon(Icon::new(IconName::ChevronDown).size_3())
                                                    .ghost()
                                                    .compact()
                                                    .disabled(ix + 1 >= total)
                                                    .on_click(move |_, _, cx| {
                                                        state_down.update(cx, |s, cx| {
                                                            s.move_item(ix, 1);
                                                            cx.notify();
                                                        });
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_0p5()
                                                    .children(actions.into_iter().map(
                                                        |(label, act)| {
                                                            let active = item.action == act;
                                                            let disabled = ix == 0
                                                                && matches!(
                                                                    act,
                                                                    RebaseAction::Squash
                                                                        | RebaseAction::Fixup
                                                                );
                                                            let st = state_for_rows.clone();
                                                            Button::new(format!(
                                                                "rebase-act-{label}-{ix}"
                                                            ))
                                                            .label(label)
                                                            .when(active, |b| b.secondary())
                                                            .when(!active, |b| b.ghost())
                                                            .toggled(active)
                                                            .compact()
                                                            .disabled(disabled)
                                                            .on_click(move |_, _, cx| {
                                                                st.update(cx, |s, cx| {
                                                                    s.set_action(ix, act);
                                                                    cx.notify();
                                                                });
                                                            })
                                                        },
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_xs()
                                                    .font_family("ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace")
                                                    .text_color(colors.muted_foreground)
                                                    .child(item.short_oid.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(if is_drop {
                                                        colors.muted_foreground
                                                    } else {
                                                        colors.foreground
                                                    })
                                                    .child(item.summary.clone()),
                                            ),
                                    )
                                    .when(needs_msg, |row| {
                                        row.when_some(msg_input, |row, input| {
                                            row.child(
                                                div().pl_8().child(
                                                    Input::new(&input)
                                                        .id(("rebase-msg", ix))
                                                        .w_full(),
                                                ),
                                            )
                                        })
                                    })
                            })),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        DialogClose::new()
                            .trigger(|button| button.label(crate::t!("common.cancel").to_string())),
                    )
                    .child(
                        DialogAction::new().child(
                            Button::new("interactive-rebase-start")
                                .label(crate::t!("rebase.start").to_string())
                                .primary(),
                        ),
                    ),
            )
            .on_ok(move |_, _, cx| {
                let plan = submit_state.read(cx).build_plan(cx);
                on_submit(submit_base.clone(), plan, cx);
                true
            })
    });
}

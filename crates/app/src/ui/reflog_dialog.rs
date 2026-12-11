use std::rc::Rc;

use githunk_git_core::ReflogEntry;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogClose, DialogFooter};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{App, Window, div, px, rems};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReflogRecoveryAction {
    Checkout,
    CreateBranch(String),
    ResetMixed,
}

pub(crate) type ReflogRecoverCallback = Rc<dyn Fn([u8; 20], ReflogRecoveryAction, &mut App)>;

pub(crate) fn open_reflog_dialog(
    entries: Vec<ReflogEntry>,
    on_recover: ReflogRecoverCallback,
    window: &mut Window,
    cx: &mut App,
) {
    let total = entries.len();
    window.open_dialog(cx, move |dialog, window, cx| {
        let colors = cx.theme().colors;
        let on_recover = on_recover.clone();
        dialog
            .title(crate::t!("reflog.title").to_string())
            .child(
                div()
                    .debug_selector(|| "reflog-browser-dialog".into())
                    .w(rems(48.).to_pixels(window.rem_size()))
                    .max_h(px(460.0))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(crate::t!("reflog.description", count = total).to_string()),
                    )
                    .child(if entries.is_empty() {
                        div()
                            .p_6()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(crate::t!("reflog.empty").to_string())
                            .into_any_element()
                    } else {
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
                            .children(entries.iter().enumerate().map(|(ix, entry)| {
                                let oid = entry.oid;
                                let short = entry.short_oid.clone();
                                let branch_name = format!("recover-{}", entry.short_oid);
                                let on_checkout = on_recover.clone();
                                let on_branch = on_recover.clone();
                                let on_reset = on_recover.clone();
                                div()
                                    .id(("reflog-row", ix))
                                    .px_3()
                                    .py_2()
                                    .border_b_1()
                                    .border_color(colors.border.opacity(0.6))
                                    .hover(|row| row.bg(colors.sidebar.opacity(0.55)))
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .w(px(76.0))
                                            .flex_shrink_0()
                                            .text_xs()
                                            .font_family("ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace")
                                            .text_color(colors.info)
                                            .child(entry.selector.clone()),
                                    )
                                    .child(
                                        div()
                                            .w(px(62.0))
                                            .flex_shrink_0()
                                            .text_xs()
                                            .font_family("ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace")
                                            .text_color(colors.muted_foreground)
                                            .child(short),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                    .text_color(colors.foreground)
                                                    .truncate()
                                                    .child(entry.action.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(colors.muted_foreground)
                                                    .truncate()
                                                    .child(entry.subject.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                Button::new(("reflog-checkout", ix))
                                                    .label(crate::t!("reflog.checkout").to_string())
                                                    .ghost()
                                                    .compact()
                                                    .on_click(move |_, _, cx| {
                                                        on_checkout(
                                                            oid,
                                                            ReflogRecoveryAction::Checkout,
                                                            cx,
                                                        );
                                                    }),
                                            )
                                            .child(
                                                Button::new(("reflog-branch", ix))
                                                    .label(crate::t!("reflog.create_branch").to_string())
                                                    .secondary()
                                                    .compact()
                                                    .on_click(move |_, _, cx| {
                                                        on_branch(
                                                            oid,
                                                            ReflogRecoveryAction::CreateBranch(
                                                                branch_name.clone(),
                                                            ),
                                                            cx,
                                                        );
                                                    }),
                                            )
                                            .child(
                                                Button::new(("reflog-reset", ix))
                                                    .label(crate::t!("reflog.reset_mixed").to_string())
                                                    .ghost()
                                                    .compact()
                                                    .on_click(move |_, _, cx| {
                                                        on_reset(
                                                            oid,
                                                            ReflogRecoveryAction::ResetMixed,
                                                            cx,
                                                        );
                                                    }),
                                            ),
                                    )
                            }))
                            .into_any_element()
                    }),
            )
            .footer(
                DialogFooter::new().child(
                    DialogClose::new()
                        .trigger(|button| button.label(crate::t!("common.dismiss").to_string())),
                ),
            )
    });
}

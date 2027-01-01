use githunk_ui::state::repo_tab::Comparison;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, FontWeight, MouseButton, div};

use super::commit_picker::{DetachedContextMode, filter_detached_picker_commits, short_oid};
use crate::shell::AppShell;

const MAX_SIDEBAR_COMMITS: usize = 200;

impl AppShell {
    /// Renders the collapsible left Commit History sidebar (Option A:
    /// Kaleidoscope + Fork style) with a pinned Working Tree entry, search box,
    /// active A → B comparison strip, and inline `A` / `B` badges on every row.
    pub(crate) fn render_detached_history_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let mono_font = cx.theme().mono_font_family.clone();
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let Some(ctx) = self.detached_diff_host.as_ref() else {
            return div().into_any_element();
        };
        let search_input = ctx.picker_search_input.clone();
        let query = search_input.read(cx).value().to_string();
        let mode = self.detached_context_mode(cx);

        let (history, worktree_change_count, can_step_newer, can_step_older) = {
            let tab_ref = tab.read(cx);
            let history = tab_ref.history().cloned();
            let (newer, older) = match (mode, history.as_ref()) {
                (DetachedContextMode::Commit(oid), Some(h)) => h
                    .commits
                    .iter()
                    .position(|c| c.oid == oid)
                    .map(|idx| (idx > 0, idx + 1 < h.commits.len()))
                    .unwrap_or((false, false)),
                _ => (false, false),
            };
            (history, tab_ref.changes().len(), newer, older)
        };

        let total_commits = history.as_ref().map_or(0, |h| h.commits.len());
        let matching_indices: Vec<usize> = history
            .as_ref()
            .map(|h| filter_detached_picker_commits(h, &query, MAX_SIDEBAR_COMMITS))
            .unwrap_or_default();

        let (side_a_oid, side_b_oid, wt_is_active, wt_is_b) = match mode {
            DetachedContextMode::WorkingTree => (None, None, true, false),
            DetachedContextMode::Commit(_) => (None, None, false, false),
            DetachedContextMode::Comparison(Comparison::Commits(pair)) => {
                (Some(pair.base), Some(pair.target), false, false)
            }
            DetachedContextMode::Comparison(Comparison::WorkingTree { oid }) => {
                (Some(oid), None, false, true)
            }
        };
        let single_selected_oid = match mode {
            DetachedContextMode::Commit(oid) => Some(oid),
            _ => None,
        };

        let comparison_banner = match mode {
            DetachedContextMode::Comparison(comparison) => {
                let (base_label, target_label, can_swap) = match comparison {
                    Comparison::Commits(pair) => {
                        (short_oid(&pair.base), short_oid(&pair.target), true)
                    }
                    Comparison::WorkingTree { oid } => (
                        short_oid(&oid),
                        t!("diff.context_working_tree").to_string(),
                        false,
                    ),
                };
                Some(
                    h_flex()
                        .id("detached-comparison-banner")
                        .mx_2p5()
                        .mb_2()
                        .px_2p5()
                        .py_1p5()
                        .rounded_md()
                        .bg(colors.primary.opacity(0.10))
                        .border_1()
                        .border_color(colors.primary.opacity(0.28))
                        .items_center()
                        .justify_between()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .px_1()
                                        .rounded_sm()
                                        .bg(colors.info)
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.primary_foreground)
                                        .child("A"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(mono_font.clone())
                                        .text_color(colors.foreground)
                                        .truncate()
                                        .child(base_label),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child("→"),
                                )
                                .child(
                                    div()
                                        .px_1()
                                        .rounded_sm()
                                        .bg(colors.primary)
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.primary_foreground)
                                        .child("B"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(mono_font.clone())
                                        .text_color(colors.foreground)
                                        .truncate()
                                        .child(target_label),
                                ),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_0p5()
                                .flex_shrink_0()
                                .when(can_swap, |row| {
                                    row.child(
                                        Button::new("detached-sidebar-swap")
                                            .icon(Icon::new(AssetIconName::ArrowLeftRight).size_3())
                                            .tooltip(t!("commit_detail.swap_comparison").to_string())
                                            .xsmall()
                                            .ghost()
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                app.detached_swap_comparison(cx);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new("detached-sidebar-exit-compare")
                                        .icon(Icon::new(AssetIconName::Close).size_3())
                                        .tooltip(t!("diff.switcher_exit_compare").to_string())
                                        .xsmall()
                                        .ghost()
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            app.detached_toggle_compare_mode(cx);
                                        })),
                                ),
                        ),
                )
            }
            _ => None,
        };

        let header = h_flex()
            .h_10()
            .px_3()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_2()
            .border_b_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .truncate()
                            .child(t!("dock.history").to_string()),
                    )
                    .when(total_commits > 0, |row| {
                        row.child(
                            div()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .bg(colors.secondary)
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(format!("{total_commits}")),
                        )
                    }),
            )
            .when(single_selected_oid.is_some() && total_commits > 1, |row| {
                row.child(
                    h_flex()
                        .items_center()
                        .gap_0p5()
                        .flex_shrink_0()
                        .child(
                            Button::new("detached-prev-commit")
                                .icon(Icon::new(AssetIconName::ChevronUp).size_3p5())
                                .tooltip(t!("diff.switcher_newer_commit").to_string())
                                .small()
                                .ghost()
                                .disabled(!can_step_newer)
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.detached_step_commit(-1, cx);
                                })),
                        )
                        .child(
                            Button::new("detached-next-commit")
                                .icon(Icon::new(AssetIconName::ChevronDown).size_3p5())
                                .tooltip(t!("diff.switcher_older_commit").to_string())
                                .small()
                                .ghost()
                                .disabled(!can_step_older)
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.detached_step_commit(1, cx);
                                })),
                        ),
                )
            });

        let wt_b_tooltip = if wt_is_b {
            t!("diff.switcher_exit_compare").to_string()
        } else {
            t!("diff.compare_side_b_tooltip").to_string()
        };

        let working_tree_row = div()
            .id("detached-sidebar-working-tree")
            .mx_2()
            .mb_1p5()
            .px_2p5()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .when(wt_is_active || wt_is_b, |row| row.bg(colors.list_active))
            .hover(|s| s.bg(colors.list_hover))
            .on_click(cx.listener(|app, _, _, cx| {
                app.detached_switch_to_working_tree(cx);
            }))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(AssetIconName::FolderGit2)
                            .size_4()
                            .text_color(colors.primary),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .truncate()
                            .child(t!("diff.context_working_tree").to_string()),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(colors.secondary)
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(format!("{worktree_change_count}")),
                    ),
            )
            .when(total_commits > 0, |row| {
                row.child(
                    div()
                        .id("detached-wt-side-b")
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .cursor_pointer()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(wt_is_b, |el| {
                            el.bg(colors.primary).text_color(colors.primary_foreground)
                        })
                        .when(!wt_is_b, |el| {
                            el.bg(colors.secondary.opacity(0.65))
                                .text_color(colors.muted_foreground)
                                .hover(|s| {
                                    s.bg(colors.primary.opacity(0.22))
                                        .text_color(colors.foreground)
                                })
                        })
                        .hoverable_tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(wt_b_tooltip.clone())
                                .build(window, cx)
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(|app, _, _, cx| {
                            cx.stop_propagation();
                            app.detached_assign_working_tree_as_b(cx);
                        }))
                        .child("B"),
                )
            });

        let list_body: AnyElement = if let Some(history) = history {
            if matching_indices.is_empty() {
                div()
                    .px_3()
                    .py_6()
                    .text_sm()
                    .text_color(colors.muted_foreground)
                    .child(t!("diff.switcher_empty").to_string())
                    .into_any_element()
            } else {
                v_flex()
                    .w_full()
                    .px_2()
                    .pb_2()
                    .gap_1()
                    .children(matching_indices.into_iter().map(|idx| {
                        let commit = &history.commits[idx];
                        let oid = commit.oid;
                        let short = short_oid(&oid);
                        let subject = commit.subject.as_str().to_owned();
                        let author = commit.author_name().to_owned();
                        let refs: Vec<String> = commit
                            .refs
                            .iter()
                            .take(2)
                            .map(|r| r.as_str().to_owned())
                            .collect();
                        let is_single = single_selected_oid == Some(oid);
                        let is_a = side_a_oid == Some(oid);
                        let is_b = side_b_oid == Some(oid);
                        let is_highlighted = is_single || is_a || is_b;
                        let a_tooltip = if is_a || is_b {
                            t!("diff.compare_swap_tooltip").to_string()
                        } else {
                            t!("diff.compare_side_a_tooltip").to_string()
                        };
                        let b_tooltip = if is_a || is_b {
                            t!("diff.compare_swap_tooltip").to_string()
                        } else {
                            t!("diff.compare_side_b_tooltip").to_string()
                        };

                        div()
                            .id(("detached-sidebar-commit", idx))
                            .w_full()
                            .px_2p5()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .when(is_highlighted, |row| row.bg(colors.list_active))
                            .hover(|s| s.bg(colors.list_hover))
                            .on_click(cx.listener(move |app, event: &gpui_kit::ClickEvent, _, cx| {
                                let mods = event.modifiers();
                                if mods.platform || mods.control {
                                    app.detached_cmd_click_commit(oid, cx);
                                } else {
                                    app.detached_switch_to_commit(oid, cx);
                                }
                            }))
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .items_center()
                                            .justify_between()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_sm()
                                                    .font_weight(if is_highlighted {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::MEDIUM
                                                    })
                                                    .text_color(colors.foreground)
                                                    .truncate()
                                                    .child(subject),
                                            )
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .flex_shrink_0()
                                                    .child(
                                                        div()
                                                            .id(("detached-commit-side-a", idx))
                                                            .px_1p5()
                                                            .py_0p5()
                                                            .rounded_sm()
                                                            .cursor_pointer()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .when(is_a, |el| {
                                                                el.bg(colors.info).text_color(
                                                                    colors.primary_foreground,
                                                                )
                                                            })
                                                            .when(!is_a, |el| {
                                                                el.bg(colors.secondary.opacity(0.55))
                                                                    .text_color(
                                                                        colors.muted_foreground,
                                                                    )
                                                                    .hover(|s| {
                                                                        s.bg(colors
                                                                            .info
                                                                            .opacity(0.22))
                                                                        .text_color(
                                                                            colors.foreground,
                                                                        )
                                                                    })
                                                            })
                                                            .hoverable_tooltip(move |window, cx| {
                                                                gpui_kit::component::tooltip::Tooltip::new(
                                                                    a_tooltip.clone(),
                                                                )
                                                                .build(window, cx)
                                                            })
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                |_, _, cx| {
                                                                    cx.stop_propagation();
                                                                },
                                                            )
                                                            .on_click(cx.listener(
                                                                move |app, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    app.detached_assign_side_a(
                                                                        oid, cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child("A"),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(("detached-commit-side-b", idx))
                                                            .px_1p5()
                                                            .py_0p5()
                                                            .rounded_sm()
                                                            .cursor_pointer()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .when(is_b, |el| {
                                                                el.bg(colors.primary).text_color(
                                                                    colors.primary_foreground,
                                                                )
                                                            })
                                                            .when(!is_b, |el| {
                                                                el.bg(colors.secondary.opacity(0.55))
                                                                    .text_color(
                                                                        colors.muted_foreground,
                                                                    )
                                                                    .hover(|s| {
                                                                        s.bg(colors
                                                                            .primary
                                                                            .opacity(0.22))
                                                                        .text_color(
                                                                            colors.foreground,
                                                                        )
                                                                    })
                                                            })
                                                            .hoverable_tooltip(move |window, cx| {
                                                                gpui_kit::component::tooltip::Tooltip::new(
                                                                    b_tooltip.clone(),
                                                                )
                                                                .build(window, cx)
                                                            })
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                |_, _, cx| {
                                                                    cx.stop_propagation();
                                                                },
                                                            )
                                                            .on_click(cx.listener(
                                                                move |app, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    app.detached_assign_side_b(
                                                                        oid, cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child("B"),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .items_center()
                                            .gap_1p5()
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_family(mono_font.clone())
                                                    .text_color(colors.muted_foreground)
                                                    .flex_shrink_0()
                                                    .child(short),
                                            )
                                            .children(refs.into_iter().map(|r| {
                                                div()
                                                    .px_1p5()
                                                    .rounded_sm()
                                                    .bg(colors.primary.opacity(0.16))
                                                    .text_xs()
                                                    .text_color(colors.primary)
                                                    .flex_shrink_0()
                                                    .child(r)
                                            }))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_xs()
                                                    .text_color(colors.muted_foreground)
                                                    .truncate()
                                                    .child(author),
                                            ),
                                    ),
                            )
                    }))
                    .into_any_element()
            }
        } else {
            div()
                .px_3()
                .py_6()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(t!("diff.switcher_no_history").to_string())
                .into_any_element()
        };

        v_flex()
            .id("detached-history-sidebar")
            .size_full()
            .bg(colors.sidebar)
            .child(header)
            .child(
                div()
                    .px_2p5()
                    .py_2()
                    .flex_shrink_0()
                    .child(Input::new(&search_input).small().cleanable(true)),
            )
            .children(comparison_banner)
            .child(working_tree_row)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .border_t_1()
                    .border_color(colors.border)
                    .pt_1p5()
                    .overflow_y_scrollbar()
                    .child(list_body),
            )
            .child(
                div()
                    .px_3()
                    .py_1p5()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(colors.border)
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .truncate()
                    .child(t!("diff.history_hint").to_string()),
            )
            .into_any_element()
    }
}

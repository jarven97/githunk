use std::rc::Rc;

use githunk_core::ChangeKind;
use githunk_diff::{DiffMode, NativeDiff};
use githunk_ui::ui::diff_viewer::render_hunk_action_bar;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::shell::PartialPatchKind;

use super::model::{DetachedRepoFileEntry, DetachedRepoFileKind, DetachedRepoSnapshot};
use super::scratch_render::render_json_error_pill_labeled;
use super::window_view::DetachedDiffWindowView;

impl DetachedDiffWindowView {
    pub(super) fn render_repo_mode(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let Some(snapshot) = self.repo_snapshot.clone() else {
            return div()
                .id("detached-repo-empty")
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(t!("diff.no_file_selected").to_string())
                .into_any_element();
        };

        let toolbar = self.render_repo_toolbar(&snapshot, cx);
        let has_json_errors =
            self.repo_json_error_before.is_some() || self.repo_json_error_after.is_some();
        let error_banner = has_json_errors.then(|| {
            div()
                .px_3()
                .py_1()
                .flex()
                .items_center()
                .gap_2()
                .bg(colors.warning.opacity(0.1))
                .border_b_1()
                .border_color(colors.border)
                .when_some(self.repo_json_error_before.clone(), |el, err| {
                    el.child(render_json_error_pill_labeled(
                        &t!("compare.left_pane"),
                        err,
                        colors,
                    ))
                })
                .when_some(self.repo_json_error_after.clone(), |el, err| {
                    el.child(render_json_error_pill_labeled(
                        &t!("compare.right_pane"),
                        err,
                        colors,
                    ))
                })
        });

        let hunk_bar = (snapshot.is_working_tree
            && snapshot.has_change
            && !self.repo_json_format
            && !self.repo_json_sort_keys
            && !snapshot.patch.is_empty())
        .then(|| {
            let view_weak = cx.weak_entity();
            let app_weak = self.app.clone();
            let on_select_hunk: githunk_ui::ui::diff_viewer::DiffSelectHunkCallback = Rc::new({
                move |hunk_ix: usize, _win: &mut Window, cx: &mut App| {
                    view_weak
                        .update(cx, |v, cx| {
                            v.repo_active_hunk_index = hunk_ix;
                            cx.notify();
                        })
                        .ok();
                }
            });
            let on_stage_patch: githunk_ui::ui::diff_viewer::DiffPatchCallback = Rc::new({
                let app_weak = app_weak.clone();
                move |patch: String, win: &mut Window, cx: &mut App| {
                    app_weak
                        .update(cx, |app, cx| {
                            app.detached_diff_apply_hunk_patch(
                                patch,
                                PartialPatchKind::Stage,
                                win,
                                cx,
                            );
                        })
                        .ok();
                }
            });
            let on_unstage_patch: githunk_ui::ui::diff_viewer::DiffPatchCallback = Rc::new({
                let app_weak = app_weak.clone();
                move |patch: String, win: &mut Window, cx: &mut App| {
                    app_weak
                        .update(cx, |app, cx| {
                            app.detached_diff_apply_hunk_patch(
                                patch,
                                PartialPatchKind::Unstage,
                                win,
                                cx,
                            );
                        })
                        .ok();
                }
            });
            let on_discard_patch: githunk_ui::ui::diff_viewer::DiffPatchCallback =
                Rc::new(move |patch: String, win: &mut Window, cx: &mut App| {
                    app_weak
                        .update(cx, |app, cx| {
                            app.detached_diff_apply_hunk_patch(
                                patch,
                                PartialPatchKind::Discard,
                                win,
                                cx,
                            );
                        })
                        .ok();
                });
            render_hunk_action_bar(
                Some(snapshot.patch.as_str()),
                snapshot.path.as_deref(),
                self.repo_active_hunk_index,
                snapshot.change_is_staged,
                snapshot.busy,
                &self.repo_diff_state,
                None,
                &on_select_hunk,
                &on_stage_patch,
                &on_unstage_patch,
                &on_discard_patch,
                colors,
                cx,
            )
        })
        .flatten();

        let drawer = self
            .drawer_open
            .then(|| self.render_repo_files_drawer(&snapshot, cx));
        let diff_body = self.render_repo_diff_body(&snapshot, window, cx);

        div()
            .id("detached-repo-diff-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .child(toolbar)
            .children(error_banner)
            .children(hunk_bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .children(drawer)
                    .child(div().flex_1().min_h_0().min_w_0().relative().flex().child(diff_body)),
            )
            .into_any_element()
    }

    fn render_repo_toolbar(
        &self,
        snapshot: &DetachedRepoSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let file_count = snapshot.files.len();
        let can_step = file_count > 1;
        let counter_label = snapshot
            .active_file_index
            .map(|idx| format!("{} / {}", idx + 1, file_count))
            .unwrap_or_else(|| format!("0 / {file_count}"));
        let path_label = snapshot
            .path
            .as_ref()
            .map(|p| {
                if let Some(old) = snapshot.old_path.as_ref().filter(|o| *o != p) {
                    format!("{} → {}", old.display(), p.display())
                } else {
                    p.display().to_string()
                }
            })
            .unwrap_or_else(|| t!("diff.no_file_selected").to_string());

        let drawer_label = t!("diff.files_drawer").to_string();
        let prev_file_label = t!("diff.prev_file").to_string();
        let next_file_label = t!("diff.next_file").to_string();
        let follow_label = if self.follow {
            t!("diff.follow").to_string()
        } else {
            t!("diff.pin").to_string()
        };
        let follow_tooltip = if self.follow {
            t!("diff.follow_tooltip").to_string()
        } else {
            t!("diff.pin_tooltip").to_string()
        };
        let search_label = t!("diff.search").to_string();
        let copy_label = t!("diff.copy_patch").to_string();
        let is_split = self.repo_diff_mode == DiffMode::Split;
        let full_context = self.repo_full_context;
        let is_json = snapshot.is_json_candidate();
        let has_patch = !self.repo_rendered_patch.is_empty();
        let patch_for_copy = self.repo_rendered_patch.clone();

        div()
            .id("detached-repo-toolbar")
            .h_9()
            .px_2p5()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .border_b_1()
            .border_color(colors.border)
            .bg(colors.background)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("detached-toggle-drawer")
                            .icon(Icon::new(AssetIconName::PanelLeft))
                            .xsmall()
                            .when(self.drawer_open, |b| b.secondary().toggled(true))
                            .when(!self.drawer_open, |b| b.ghost())
                            .tooltip(drawer_label.clone())
                            .accessibility_label(drawer_label)
                            .on_click(cx.listener(|view, _, _, cx| view.toggle_drawer(cx))),
                    )
                    .child(
                        Button::new("detached-prev-file")
                            .icon(Icon::new(AssetIconName::ChevronUp))
                            .ghost()
                            .xsmall()
                            .disabled(!can_step)
                            .tooltip(prev_file_label.clone())
                            .accessibility_label(prev_file_label)
                            .on_click(cx.listener(|view, _, _, cx| {
                                let app = view.app.clone();
                                cx.defer(move |cx| {
                                    app.update(cx, |app, cx| app.step_detached_repo_file(-1, cx))
                                        .ok();
                                });
                            })),
                    )
                    .child(
                        Button::new("detached-next-file")
                            .icon(Icon::new(AssetIconName::ChevronDown))
                            .ghost()
                            .xsmall()
                            .disabled(!can_step)
                            .tooltip(next_file_label.clone())
                            .accessibility_label(next_file_label)
                            .on_click(cx.listener(|view, _, _, cx| {
                                let app = view.app.clone();
                                cx.defer(move |cx| {
                                    app.update(cx, |app, cx| app.step_detached_repo_file(1, cx))
                                        .ok();
                                });
                            })),
                    )
                    .when(file_count > 0, |el| {
                        el.child(
                            div()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .bg(colors.muted)
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(counter_label),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(path_label),
                    )
                    .when(snapshot.added > 0 || snapshot.removed > 0, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .child(
                                    div()
                                        .text_color(colors.success)
                                        .child(format!("+{}", snapshot.added)),
                                )
                                .child(
                                    div()
                                        .text_color(colors.danger)
                                        .child(format!("−{}", snapshot.removed)),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("detached-follow-toggle")
                            .icon(Icon::new(if self.follow {
                                AssetIconName::Link
                            } else {
                                AssetIconName::Pin
                            }))
                            .label(follow_label)
                            .xsmall()
                            .when(!self.follow, |b| b.secondary().toggled(true))
                            .when(self.follow, |b| b.ghost())
                            .tooltip(follow_tooltip)
                            .on_click(cx.listener(|view, _, _, cx| view.toggle_follow(cx))),
                    )
                    .when(is_json, |el| {
                        el.child(
                            Button::new("detached-repo-json-format")
                                .label(t!("diff.json_format").to_string())
                                .xsmall()
                                .when(self.repo_json_format, |b| b.secondary().toggled(true))
                                .when(!self.repo_json_format, |b| b.ghost())
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.toggle_repo_json_format(cx);
                                })),
                        )
                        .child(
                            Button::new("detached-repo-json-sort")
                                .label(t!("diff.json_sort_keys").to_string())
                                .xsmall()
                                .when(self.repo_json_sort_keys, |b| b.secondary().toggled(true))
                                .when(!self.repo_json_sort_keys, |b| b.ghost())
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.toggle_repo_json_sort_keys(cx);
                                })),
                        )
                    })
                    .when(snapshot.is_working_tree && snapshot.has_change, |el| {
                        el.child(
                            Button::new("detached-repo-stage-file")
                                .label(if snapshot.change_is_staged {
                                    t!("diff.unstage").to_string()
                                } else {
                                    t!("diff.stage").to_string()
                                })
                                .primary()
                                .xsmall()
                                .disabled(snapshot.busy)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    let app = view.app.clone();
                                    cx.defer(move |cx| {
                                        app.update(cx, |app, cx| {
                                            app.detached_diff_stage_active_file(cx);
                                        })
                                        .ok();
                                    });
                                })),
                        )
                    })
                    .child(
                        Button::new("detached-repo-split-unified")
                            .label(if is_split {
                                t!("diff.split").to_string()
                            } else {
                                t!("diff.unified").to_string()
                            })
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let next = if is_split {
                                    DiffMode::Unified
                                } else {
                                    DiffMode::Split
                                };
                                view.set_diff_mode(next, cx);
                            })),
                    )
                    .child(
                        Button::new("detached-repo-full-context")
                            .label(t!("diff.full_context").to_string())
                            .xsmall()
                            .when(full_context, |b| b.secondary().toggled(true))
                            .when(!full_context, |b| b.ghost())
                            .on_click(cx.listener(|view, _, _, cx| view.toggle_full_context(cx))),
                    )
                    .child(
                        Button::new("detached-repo-search")
                            .icon(Icon::new(AssetIconName::Search))
                            .xsmall()
                            .when(self.search_open, |b| b.secondary().toggled(true))
                            .when(!self.search_open, |b| b.ghost())
                            .tooltip(search_label.clone())
                            .accessibility_label(search_label)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.toggle_search(window, cx);
                            })),
                    )
                    .when(has_patch, |el| {
                        el.child(
                            Button::new("detached-repo-copy-patch")
                                .icon(Icon::new(AssetIconName::Copy))
                                .ghost()
                                .xsmall()
                                .tooltip(copy_label.clone())
                                .accessibility_label(copy_label)
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        patch_for_copy.as_ref().clone(),
                                    ));
                                }),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_repo_files_drawer(
        &self,
        snapshot: &DetachedRepoSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let files = snapshot.files.clone();

        div()
            .id("detached-repo-files-drawer")
            .w(px(240.0))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(colors.border)
            .bg(colors.sidebar)
            .child(
                div()
                    .h_7()
                    .px_2p5()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(colors.border)
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted_foreground)
                    .child(format!("{} ({})", t!("diff.files_drawer"), files.len())),
            )
            .child(
                div()
                    .id("detached-repo-files-list")
                    .flex_1()
                    .min_h_0()
                    .p_1()
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(files.into_iter().enumerate().map(|(ix, entry)| {
                        self.render_drawer_file_row(ix, entry, colors, cx)
                    })),
            )
            .into_any_element()
    }

    fn render_drawer_file_row(
        &self,
        ix: usize,
        entry: DetachedRepoFileEntry,
        colors: gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = entry.is_selected;
        let name = entry
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| entry.path.display().to_string());
        let parent = entry
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.display().to_string());
        let (status_char, status_color) = status_badge(entry.status, colors);
        let stage_tag = match entry.kind {
            DetachedRepoFileKind::WorkingTreeStaged => Some("S"),
            DetachedRepoFileKind::WorkingTreeUnstaged => Some("U"),
            _ => None,
        };
        let click_entry = entry.clone();

        div()
            .id(("detached-drawer-file", ix))
            .px_2()
            .py_1()
            .rounded_sm()
            .flex()
            .items_center()
            .gap_1p5()
            .text_xs()
            .cursor_pointer()
            .when(selected, |el| {
                el.bg(colors.list_active)
                    .text_color(colors.foreground)
                    .font_weight(FontWeight::MEDIUM)
            })
            .when(!selected, |el| {
                el.text_color(colors.foreground)
                    .hover(|h| h.bg(colors.list_hover))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _, _, cx| {
                    let app = view.app.clone();
                    let target = click_entry.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| app.select_detached_repo_file(target, cx))
                            .ok();
                    });
                }),
            )
            .child(
                div()
                    .w_3()
                    .flex_shrink_0()
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(status_color)
                    .child(status_char),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().child(name))
                    .when_some(parent, |el, dir| {
                        el.child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(dir),
                        )
                    }),
            )
            .when_some(stage_tag, |el, tag| {
                el.child(
                    div()
                        .px_1()
                        .rounded_sm()
                        .bg(colors.muted)
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(tag),
                )
            })
            .into_any_element()
    }

    fn render_repo_diff_body(
        &mut self,
        snapshot: &DetachedRepoSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        if let Some(error) = snapshot.error.as_ref() {
            return div()
                .flex_1()
                .p_6()
                .text_sm()
                .text_color(colors.danger)
                .child(t!("diff.load_failed", error = error).to_string())
                .into_any_element();
        }
        if snapshot.loading {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(Icon::new(AssetIconName::Loader).size_4())
                .child(t!("diff.loading").to_string())
                .into_any_element();
        }
        if self.repo_diff_state.read(cx).files().is_empty() {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(t!("diff.select_file_hint").to_string())
                .into_any_element();
        }

        // Reuse live review / PR annotation overlay layer from AppShell.
        let annotation_layer = if !snapshot.is_working_tree {
            self.app
                .upgrade()
                .and_then(|app| app.update(cx, |app, cx| app.diff_annotation_layer(window, cx)))
        } else {
            None
        };
        let (span_highlights, decorations) = self.search_state.build_highlights(colors);
        let search_bar = self.build_local_search_bar(cx);
        let diff_el = NativeDiff::new(&self.repo_diff_state)
            .font_size(githunk_ui::current_code_diff_font_size(cx))
            .overlay(annotation_layer)
            .span_highlights(span_highlights)
            .decorations(decorations)
            .show_add_comment_gutter(false);

        div()
            .id("detached-repo-diff-surface")
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .size_full()
            .flex()
            .flex_col()
            .child(diff_el)
            .children(search_bar)
            .into_any_element()
    }
}

fn status_badge(
    status: ChangeKind,
    colors: gpui_kit::component::ThemeColor,
) -> (&'static str, Hsla) {
    match status {
        ChangeKind::Added | ChangeKind::Untracked => ("A", colors.success),
        ChangeKind::Deleted => ("D", colors.danger),
        ChangeKind::TypeChanged => ("T", colors.info),
        ChangeKind::Conflict => ("!", colors.warning),
        ChangeKind::Modified => ("M", colors.warning),
    }
}

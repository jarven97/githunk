use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{DiffConflictResolution, DiffFileStatus};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Disableable, Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Window, div};

use super::DiffViewFlags;
use super::types::{DiffViewerCallbacks, DiffViewerProps};

pub(super) fn render_conflict_bar(
    props: &DiffViewerProps,
    callbacks: &DiffViewerCallbacks,
    flags: &DiffViewFlags,
    colors: ThemeColor,
    cx: &App,
) -> Option<AnyElement> {
    let selected_path = &props.selected_path;
    let diff_state = &props.diff_state;
    let busy = props.busy;
    let saving_resolved = props.saving_resolved;
    let conflict = &props.conflict;
    let is_conflict_view = flags.is_conflict_view;
    let conflict_mode = flags.conflict_mode;
    let showing_structured_conflict = flags.showing_structured_conflict;

    let conflict_bar = is_conflict_view.then(|| {
        let state_ref = diff_state.read(cx);
        let conflict_file = state_ref
            .files()
            .first()
            .filter(|file| file.status() == DiffFileStatus::Conflicted);
        let conflict_path_str = conflict_file
            .map(|file| file.path().clone())
            .unwrap_or_default();

        let (total_conflicts, resolved_conflicts, all_resolved, resolved_text) =
            if showing_structured_conflict
                && let Some(model) = conflict.as_ref().and_then(|c| c.model.as_ref())
            {
                let total = model.total_conflicts();
                let resolved = model.resolved_conflicts();
                let ready = model.is_ready_to_save();
                let text = ready.then(|| model.live_result());
                (total, resolved, ready, text)
            } else {
                let total = conflict_file.map_or(0, |file| file.conflicts().len());
                let resolved = if total > 0 {
                    (0..total)
                        .filter(|&ix| {
                            state_ref
                                .conflict_resolution(&conflict_path_str, ix)
                                .is_some()
                        })
                        .count()
                } else {
                    0
                };
                let all = total == 0 || resolved == total;
                let text = (total > 0 && all)
                    .then(|| state_ref.resolved_text(&conflict_path_str))
                    .flatten();
                (total, resolved, all, text)
            };

        let status_color = if all_resolved {
            colors.success
        } else {
            colors.warning
        };
        let status_icon = if all_resolved {
            AssetIconName::Check
        } else {
            AssetIconName::TriangleAlert
        };
        let status_text = if total_conflicts == 0 {
            crate::t!("conflict.no_markers").to_string()
        } else if all_resolved {
            crate::t!("conflict.all_resolved", count = total_conflicts).to_string()
        } else {
            crate::t!(
                "conflict.progress",
                resolved = resolved_conflicts,
                total = total_conflicts
            )
            .to_string()
        };

        let remaining_files = conflict
            .as_ref()
            .map(|c| c.remaining_conflicted_files)
            .unwrap_or(0);
        let show_base = conflict.as_ref().is_some_and(|c| c.show_base);
        let has_base_stage = conflict
            .as_ref()
            .and_then(|c| c.model.as_ref())
            .is_some_and(|m| m.has_base_stage);

        let apply_all = |resolution: Option<DiffConflictResolution>,
                         choice: crate::ui::ConflictHunkChoice| {
            let state = diff_state.clone();
            let path = conflict_path_str.clone();
            let on_apply = conflict.as_ref().map(|c| c.on_apply_all.clone());
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                if showing_structured_conflict && let Some(on_apply) = on_apply.as_ref() {
                    on_apply(choice, window, cx);
                } else {
                    state.update(cx, |state, cx| {
                        for ix in 0..total_conflicts {
                            state.resolve_conflict(&path, ix, resolution, cx);
                        }
                    });
                }
            }
        };

        div()
            .debug_selector(|| "diff-conflict-bar".into())
            .flex_shrink_0()
            .px_3()
            .py_1p5()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .bg(status_color.opacity(0.08))
            .border_b_1()
            .border_color(colors.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(status_color)
                    .child(Icon::new(status_icon).size_3p5().text_color(status_color))
                    .child(status_text),
            )
            .when(remaining_files > 1, |bar| {
                bar.child(Tag::new().text_color(colors.muted_foreground).child(
                    crate::t!("conflict.queue_badge", remaining = remaining_files).to_string(),
                ))
            })
            .when_some(conflict.as_ref(), |bar, layer| {
                let on_mode_inline = layer.on_set_mode.clone();
                let on_mode_2plus1 = layer.on_set_mode.clone();
                let on_mode_3col = layer.on_set_mode.clone();
                let on_toggle_base = layer.on_toggle_show_base.clone();
                let on_prev_unresolved = layer.on_step_unresolved.clone();
                let on_next_unresolved = layer.on_step_unresolved.clone();
                bar.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .child(
                            Button::new("conflict-mode-inline")
                                .debug_selector(|| "conflict-mode-inline".into())
                                .label(crate::t!("conflict.mode_inline").to_string())
                                .when(
                                    conflict_mode == crate::settings::ConflictViewMode::Inline,
                                    |b| b.secondary(),
                                )
                                .when(
                                    conflict_mode != crate::settings::ConflictViewMode::Inline,
                                    |b| b.ghost(),
                                )
                                .compact()
                                .on_click(move |_, window, cx| {
                                    on_mode_inline(
                                        crate::settings::ConflictViewMode::Inline,
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new("conflict-mode-2plus1")
                                .debug_selector(|| "conflict-mode-2plus1".into())
                                .label(crate::t!("conflict.mode_2plus1").to_string())
                                .when(
                                    conflict_mode == crate::settings::ConflictViewMode::TwoPlusOne,
                                    |b| b.secondary(),
                                )
                                .when(
                                    conflict_mode != crate::settings::ConflictViewMode::TwoPlusOne,
                                    |b| b.ghost(),
                                )
                                .compact()
                                .on_click(move |_, window, cx| {
                                    on_mode_2plus1(
                                        crate::settings::ConflictViewMode::TwoPlusOne,
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new("conflict-mode-3col")
                                .debug_selector(|| "conflict-mode-3col".into())
                                .label(crate::t!("conflict.mode_3col").to_string())
                                .when(
                                    conflict_mode == crate::settings::ConflictViewMode::ThreeColumn,
                                    |b| b.secondary(),
                                )
                                .when(
                                    conflict_mode != crate::settings::ConflictViewMode::ThreeColumn,
                                    |b| b.ghost(),
                                )
                                .compact()
                                .on_click(move |_, window, cx| {
                                    on_mode_3col(
                                        crate::settings::ConflictViewMode::ThreeColumn,
                                        window,
                                        cx,
                                    );
                                }),
                        ),
                )
                .when(showing_structured_conflict, |bar| {
                    let inline_editing = layer.inline_editing;
                    let on_toggle_inline_edit = layer.on_toggle_inline_editing.clone();
                    let on_undo = layer.on_undo.clone();
                    let on_redo = layer.on_redo.clone();
                    let can_undo = layer.model.as_ref().is_some_and(|m| m.has_undo());
                    let can_redo = layer.model.as_ref().is_some_and(|m| m.has_redo());
                    bar.child(
                        Button::new("conflict-toggle-base")
                            .debug_selector(|| "conflict-toggle-base".into())
                            .label(crate::t!("conflict.show_base").to_string())
                            .when(show_base, |b| b.secondary())
                            .when(!show_base, |b| b.ghost())
                            .toggled(show_base)
                            .compact()
                            .disabled(!has_base_stage)
                            .tooltip(crate::t!("conflict.show_base_tooltip").to_string())
                            .on_click(move |event, window, cx| {
                                on_toggle_base(event, window, cx);
                            }),
                    )
                    .when(
                        conflict_mode == crate::settings::ConflictViewMode::Inline,
                        |bar| {
                            bar.child(
                                Button::new("conflict-toggle-inline-edit")
                                    .debug_selector(|| "conflict-toggle-inline-edit".into())
                                    .label(if inline_editing {
                                        crate::t!("conflict.back_to_hunks").to_string()
                                    } else {
                                        crate::t!("conflict.edit_inline").to_string()
                                    })
                                    .when(inline_editing, |b| b.secondary())
                                    .when(!inline_editing, |b| b.ghost())
                                    .toggled(inline_editing)
                                    .compact()
                                    .disabled(busy)
                                    .on_click(move |event, window, cx| {
                                        on_toggle_inline_edit(event, window, cx);
                                    }),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .child(
                                Button::new("conflict-undo")
                                    .debug_selector(|| "conflict-undo".into())
                                    .label(crate::t!("conflict.undo").to_string())
                                    .ghost()
                                    .compact()
                                    .disabled(busy || !can_undo)
                                    .on_click(move |event, window, cx| {
                                        on_undo(event, window, cx);
                                    }),
                            )
                            .child(
                                Button::new("conflict-redo")
                                    .debug_selector(|| "conflict-redo".into())
                                    .label(crate::t!("conflict.redo").to_string())
                                    .ghost()
                                    .compact()
                                    .disabled(busy || !can_redo)
                                    .on_click(move |event, window, cx| {
                                        on_redo(event, window, cx);
                                    }),
                            ),
                    )
                })
                .when(total_conflicts > 0, |bar| {
                    bar.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .child(
                                Button::new("conflict-prev-unresolved")
                                    .debug_selector(|| "conflict-prev-unresolved".into())
                                    .icon(Icon::new(AssetIconName::ChevronUp).size_3())
                                    .ghost()
                                    .compact()
                                    .disabled(busy || all_resolved)
                                    .tooltip(crate::t!("conflict.prev_unresolved").to_string())
                                    .on_click(move |_, window, cx| {
                                        on_prev_unresolved(false, window, cx);
                                    }),
                            )
                            .child(
                                Button::new("conflict-next-unresolved")
                                    .debug_selector(|| "conflict-next-unresolved".into())
                                    .icon(Icon::new(AssetIconName::ChevronDown).size_3())
                                    .ghost()
                                    .compact()
                                    .disabled(busy || all_resolved)
                                    .tooltip(crate::t!("conflict.next_unresolved").to_string())
                                    .on_click(move |_, window, cx| {
                                        on_next_unresolved(true, window, cx);
                                    }),
                            ),
                    )
                })
            })
            .child(div().flex_1())
            .when(total_conflicts > 0, |bar| {
                bar.child(
                    Button::new("conflict-accept-all-current")
                        .label(crate::t!("conflict.accept_all_current").to_string())
                        .secondary()
                        .compact()
                        .disabled(busy)
                        .on_click(apply_all(
                            Some(DiffConflictResolution::Current),
                            crate::ui::ConflictHunkChoice::Current,
                        )),
                )
                .child(
                    Button::new("conflict-accept-all-incoming")
                        .label(crate::t!("conflict.accept_all_incoming").to_string())
                        .secondary()
                        .compact()
                        .disabled(busy)
                        .on_click(apply_all(
                            Some(DiffConflictResolution::Incoming),
                            crate::ui::ConflictHunkChoice::Incoming,
                        )),
                )
                .child(
                    Button::new("conflict-accept-all-both")
                        .label(crate::t!("conflict.accept_all_both").to_string())
                        .ghost()
                        .compact()
                        .disabled(busy)
                        .on_click(apply_all(
                            Some(DiffConflictResolution::Both),
                            crate::ui::ConflictHunkChoice::BothCurrentFirst,
                        )),
                )
                .child(
                    Button::new("conflict-reset-all")
                        .label(crate::t!("conflict.reset").to_string())
                        .ghost()
                        .compact()
                        .disabled(busy || resolved_conflicts == 0)
                        .on_click(apply_all(None, crate::ui::ConflictHunkChoice::Unresolved)),
                )
            })
            .child({
                let save_path = selected_path.clone();
                let on_save_resolved = callbacks.on_save_resolved.clone();
                let on_stage_selected = callbacks.on_stage_selected.clone();
                Button::new("conflict-save-and-stage")
                    .label(crate::t!("conflict.save_and_stage").to_string())
                    .primary()
                    .compact()
                    .loading(saving_resolved)
                    .disabled(busy || !all_resolved)
                    .on_click(move |event, window, cx| {
                        if let (Some(path), Some(text)) = (save_path.clone(), resolved_text.clone())
                        {
                            on_save_resolved(path, text, window, cx);
                        } else {
                            on_stage_selected(event, window, cx);
                        }
                    })
            })
    });

    conflict_bar.map(IntoElement::into_any_element)
}

pub(super) fn render_submodule_conflict_bar(
    props: &DiffViewerProps,
    callbacks: &DiffViewerCallbacks,
    flags: &DiffViewFlags,
    colors: ThemeColor,
) -> Option<AnyElement> {
    let selected_path = &props.selected_path;
    let busy = props.busy;
    let submodule_exists = props.submodule_exists;
    let is_submodule_conflict = flags.is_submodule_conflict;

    let submodule_conflict_bar = is_submodule_conflict.then(|| {
        let path = selected_path.clone();
        let on_resolve = callbacks.on_resolve_submodule_conflict.clone();
        div()
            .debug_selector(|| "diff-submodule-conflict-bar".into())
            .flex_shrink_0()
            .px_3()
            .py_1p5()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .bg(colors.warning.opacity(0.08))
            .border_b_1()
            .border_color(colors.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(colors.warning)
                    .child(
                        Icon::new(AssetIconName::TriangleAlert)
                            .size_3p5()
                            .text_color(colors.warning),
                    )
                    .child(crate::t!("conflict.submodule_banner").to_string()),
            )
            .child(div().flex_1())
            .child(
                Button::new("submodule-conflict-accept-current")
                    .debug_selector(|| "submodule-conflict-accept-current".into())
                    .label(crate::t!("conflict.accept_current").to_string())
                    .secondary()
                    .compact()
                    .disabled(busy)
                    .on_click({
                        let path = path.clone();
                        let on_resolve = on_resolve.clone();
                        move |_, window, cx| {
                            if let Some(path) = path.clone() {
                                on_resolve(
                                    path,
                                    githunk_core::SubmoduleConflictResolution::Current,
                                    window,
                                    cx,
                                );
                            }
                        }
                    }),
            )
            .child(
                Button::new("submodule-conflict-accept-incoming")
                    .debug_selector(|| "submodule-conflict-accept-incoming".into())
                    .label(crate::t!("conflict.accept_incoming").to_string())
                    .secondary()
                    .compact()
                    .disabled(busy)
                    .on_click({
                        let path = path.clone();
                        let on_resolve = on_resolve.clone();
                        move |_, window, cx| {
                            if let Some(path) = path.clone() {
                                on_resolve(
                                    path,
                                    githunk_core::SubmoduleConflictResolution::Incoming,
                                    window,
                                    cx,
                                );
                            }
                        }
                    }),
            )
            .child(
                Button::new("submodule-conflict-use-worktree")
                    .debug_selector(|| "submodule-conflict-use-worktree".into())
                    .label(crate::t!("conflict.submodule_use_worktree").to_string())
                    .ghost()
                    .compact()
                    .disabled(busy || !submodule_exists)
                    .on_click(move |_, window, cx| {
                        if let Some(path) = path.clone() {
                            on_resolve(
                                path,
                                githunk_core::SubmoduleConflictResolution::WorkingTree,
                                window,
                                cx,
                            );
                        }
                    }),
            )
    });

    submodule_conflict_bar.map(IntoElement::into_any_element)
}

use std::rc::Rc;
use std::sync::Arc;

use githunk_diff::DiffMode;
use githunk_ui::ui::{
    CodePointerCallbacks, DiffViewerCallbacks, DiffViewerProps, render_diff,
};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::shell::PartialPatchKind;

use super::repo_window::DetachedRepoDiffWindowView;
use super::scratch_render::render_json_error_pill;

impl DetachedRepoDiffWindowView {
    pub(super) fn render_diff_pane(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let view_weak = cx.weak_entity();
        let app_weak = self.app.clone();
        let window_id = self.window_id;
        let scope_count = self.multi_file_scope_count();
        let can_toggle_multi_file = scope_count > 1;
        let multi_file_active = self.multi_file && can_toggle_multi_file;

        // Build JSON transform controls to inject into the reused DiffViewer toolbar
        // (single-file JSON mode only; disabled while viewing multi-file diff).
        let mut toolbar_extras: Vec<AnyElement> = Vec::new();
        if !multi_file_active && self.snapshot.is_json_candidate() {
            let format_on = self.json_format;
            let sort_on = self.json_sort_keys;
            toolbar_extras.push(
                Button::new("detached-repo-json-format")
                    .label(t!("diff.json_format").to_string())
                    .xsmall()
                    .when(format_on, |b| b.secondary().toggled(true))
                    .when(!format_on, |b| b.ghost())
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.toggle_json_format(cx);
                    }))
                    .into_any_element(),
            );
            toolbar_extras.push(
                Button::new("detached-repo-json-sort")
                    .label(t!("diff.json_sort_keys").to_string())
                    .xsmall()
                    .when(sort_on, |b| b.secondary().toggled(true))
                    .when(!sort_on, |b| b.ghost())
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.toggle_json_sort_keys(cx);
                    }))
                    .into_any_element(),
            );
            if let Some(err) = self
                .json_error_before
                .clone()
                .or_else(|| self.json_error_after.clone())
            {
                toolbar_extras.push(render_json_error_pill(err, colors));
            }
        }

        let (span_highlights, decorations) = self.search.build_highlights(colors);
        let search_overlays: Vec<AnyElement> = self
            .search
            .render_overlay(
                "detached-repo",
                cx,
                |view, _, cx| {
                    view.search.step(false, &view.diff_state, cx);
                    cx.notify();
                },
                |view, _, cx| {
                    view.search.step(true, &view.diff_state, cx);
                    cx.notify();
                },
                |view, window, cx| {
                    view.close_search(window, cx);
                },
            )
            .into_iter()
            .collect();

        let has_diff = if multi_file_active {
            !self.diff_state.read(cx).files().is_empty() || self.multi_file_loading.is_some()
        } else {
            !self.snapshot.loading
                && self.snapshot.error.is_none()
                && self.snapshot.path.is_some()
        };

        let patch_for_hunks = if multi_file_active || self.json_format || self.json_sort_keys {
            // Hunk actions only apply cleanly to a single untransformed Git patch.
            None
        } else {
            Some(Arc::clone(&self.snapshot.patch))
        };

        let overview_patch = if multi_file_active {
            Some(Arc::clone(&self.multi_file_patch))
        } else {
            Some(Arc::clone(&self.rendered_patch))
        };
        let (added, removed) = if multi_file_active {
            (self.multi_file_added, self.multi_file_removed)
        } else {
            (self.snapshot.added, self.snapshot.removed)
        };

        let props = DiffViewerProps {
            selected_path: self.snapshot.path.clone(),
            old_path: if multi_file_active {
                None
            } else {
                self.snapshot.old_path.clone()
            },
            has_diff,
            error: self.snapshot.error.clone(),
            is_working_tree: self.snapshot.is_working_tree,
            has_change: self.snapshot.has_change,
            change_is_staged: self.snapshot.change_is_staged,
            change_is_conflict: false,
            added,
            removed,
            diff_state: self.diff_state.clone(),
            busy: self.snapshot.busy,
            staging_selected: false,
            saving_resolved: false,
            submodule: None,
            submodule_exists: false,
            custom_renderer_view: None,
            custom_renderer_label: None,
            custom_renderer_supports_source_toggle: false,
            custom_renderer_active: false,
            custom_renderer_toolbar_extras: toolbar_extras,
            patch: patch_for_hunks,
            overview_patch,
            active_hunk_index: self.active_hunk_index,
            split_ratio: self.split_ratio,
            full_context: self.full_context,
            multi_file: multi_file_active,
            can_toggle_multi_file,
            multi_file_count: scope_count,
            multi_file_loading: self.multi_file_loading,
            inline_mode: self.inline_mode,
            search_open: self.search.open,
            span_highlights,
            decorations,
            selected_range: None,
            search_overlays,
            annotations: None,
            blame: None,
            file_history: None,
            conflict: None,
        };

        let pointer = CodePointerCallbacks {
            on_line_hover: Rc::new({
                let view = view_weak.clone();
                move |pos, _, cx| {
                    view.update(cx, |v, _| {
                        v.hovered_line = pos.cloned();
                    })
                    .ok();
                }
            }),
            on_hover_exit: Rc::new({
                let view = view_weak.clone();
                move |_, cx| {
                    view.update(cx, |v, _| {
                        v.hovered_line = None;
                    })
                    .ok();
                }
            }),
            on_mouse_down: Rc::new(|_, _, _| {}),
            on_mouse_up: Rc::new(|_, _, _| {}),
            on_context_menu: Some(Rc::new({
                let view = view_weak.clone();
                let app = app_weak.clone();
                move |menu, _window, cx| {
                    build_detached_diff_context_menu(menu, view.clone(), app.clone(), window_id, cx)
                }
            })),
        };

        let callbacks = DiffViewerCallbacks {
            on_set_mode: Rc::new({
                let view = view_weak.clone();
                move |_, mode, _, cx| {
                    view.update(cx, |v, cx| v.set_diff_mode(mode, cx)).ok();
                }
            }),
            on_set_split_ratio: Rc::new({
                let view = view_weak.clone();
                move |ratio, _, _, cx| {
                    view.update(cx, |v, cx| v.set_split_ratio(ratio, cx)).ok();
                }
            }),
            on_toggle_markdown_preview: Rc::new(|_, _, _| {}),
            on_toggle_full_context: Rc::new({
                let view = view_weak.clone();
                move |_, _, cx| {
                    view.update(cx, |v, cx| v.toggle_full_context(cx)).ok();
                }
            }),
            on_set_inline_mode: Rc::new({
                let view = view_weak.clone();
                move |_, mode, _, cx| {
                    view.update(cx, |v, cx| v.set_inline_mode(mode, cx)).ok();
                }
            }),
            on_toggle_search: Rc::new({
                let view = view_weak.clone();
                move |_, window, cx| {
                    view.update(cx, |v, cx| v.toggle_search(window, cx)).ok();
                }
            }),
            on_toggle_multi_file: Rc::new({
                let view = view_weak.clone();
                move |_, _, cx| {
                    view.update(cx, |v, cx| v.toggle_multi_file(cx)).ok();
                }
            }),
            on_text_hover: Rc::new(|_, _, _| {}),
            on_line_click: Rc::new(|_, _, _| {}),
            pointer,
            on_copy_patch: Rc::new(|patch, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(patch));
            }),
            on_enter_submodule: Rc::new(|_, _, _| {}),
            on_resolve_submodule_conflict: Rc::new(|_, _, _, _| {}),
            on_stage_selected: Rc::new({
                let app = app_weak.clone();
                let path = self.snapshot.path.clone();
                let staged = self.snapshot.change_is_staged;
                move |_, _, cx| {
                    if let Some(path) = path.clone() {
                        app.update(cx, |app, cx| {
                            app.detached_repo_stage_file(window_id, path, staged, cx);
                        })
                        .ok();
                    }
                }
            }),
            on_select_hunk: Rc::new({
                let view = view_weak.clone();
                move |idx, _, cx| {
                    view.update(cx, |v, cx| {
                        v.active_hunk_index = idx;
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_stage_patch: Rc::new({
                let app = app_weak.clone();
                move |patch, window, cx| {
                    app.update(cx, |app, cx| {
                        app.detached_repo_apply_hunk_patch(
                            window_id,
                            patch,
                            PartialPatchKind::Stage,
                            window,
                            cx,
                        );
                    })
                    .ok();
                }
            }),
            on_unstage_patch: Rc::new({
                let app = app_weak.clone();
                move |patch, window, cx| {
                    app.update(cx, |app, cx| {
                        app.detached_repo_apply_hunk_patch(
                            window_id,
                            patch,
                            PartialPatchKind::Unstage,
                            window,
                            cx,
                        );
                    })
                    .ok();
                }
            }),
            on_discard_patch: Rc::new({
                let app = app_weak.clone();
                move |patch, window, cx| {
                    app.update(cx, |app, cx| {
                        app.detached_repo_apply_hunk_patch(
                            window_id,
                            patch,
                            PartialPatchKind::Discard,
                            window,
                            cx,
                        );
                    })
                    .ok();
                }
            }),
            on_save_resolved: Rc::new(|_, _, _, _| {}),
            // Already in a detached window: hide the Pop-Out button.
            on_pop_out: None,
            on_close: Rc::new({
                let view = view_weak;
                move |_, window, cx| {
                    view.update(cx, |v, cx| v.close_self_window(window, cx))
                        .ok();
                }
            }),
            on_request_redraw: None,
        };

        render_diff(props, callbacks, cx).into_any_element()
    }
}

fn build_detached_diff_context_menu(
    mut menu: PopupMenu,
    view: WeakEntity<DetachedRepoDiffWindowView>,
    app: WeakEntity<crate::shell::AppShell>,
    window_id: u64,
    cx: &App,
) -> PopupMenu {
    let Some(view_entity) = view.upgrade() else {
        return menu;
    };
    let (patch, path, mode, full_context) = {
        let v = view_entity.read(cx);
        let patch = if v.multi_file_active() {
            v.multi_file_patch.as_ref().clone()
        } else {
            v.rendered_patch.as_ref().clone()
        };
        (patch, v.snapshot.path.clone(), v.diff_mode, v.full_context)
    };

    if !patch.is_empty() {
        menu = menu.item(
            PopupMenuItem::new(t!("diff.copy_patch").to_string()).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(patch.clone()));
            }),
        );
    }

    if let Some(path) = path {
        menu = menu
            .item(
                PopupMenuItem::new(t!("files.copy_path").to_string()).on_click({
                    let app = app.clone();
                    let path = path.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| {
                            app.detached_repo_copy_path(window_id, path.clone(), cx);
                        })
                        .ok();
                    }
                }),
            )
            .item(
                PopupMenuItem::new(t!("files.open_file").to_string()).on_click({
                    let app = app.clone();
                    let path = path.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| {
                            app.detached_repo_open_default(window_id, path.clone(), false, cx);
                        })
                        .ok();
                    }
                }),
            );
        #[cfg(not(target_family = "wasm"))]
        {
            menu = menu.item(
                PopupMenuItem::new(t!("files.reveal_in_file_manager").to_string()).on_click({
                    let app = app;
                    let path = path;
                    move |_, _, cx| {
                        app.update(cx, |app, cx| {
                            app.detached_repo_open_default(window_id, path.clone(), true, cx);
                        })
                        .ok();
                    }
                }),
            );
        }
    }

    let toggle_mode_label = if mode == DiffMode::Split {
        t!("diff.unified").to_string()
    } else {
        t!("diff.split").to_string()
    };
    let next_mode = if mode == DiffMode::Split {
        DiffMode::Unified
    } else {
        DiffMode::Split
    };

    menu.separator()
        .item(PopupMenuItem::new(toggle_mode_label).on_click({
            let view = view.clone();
            move |_, _, cx| {
                view.update(cx, |v, cx| v.set_diff_mode(next_mode, cx)).ok();
            }
        }))
        .item(
            PopupMenuItem::new(t!("diff.full_context").to_string())
                .checked(full_context)
                .on_click(move |_, _, cx| {
                    view.update(cx, |v, cx| v.toggle_full_context(cx)).ok();
                }),
        )
}

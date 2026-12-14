use super::*;

impl GitHunk {
    pub(crate) fn commit_menu_host(app: WeakEntity<Self>) -> ui::CommitMenuHost {
        ui::CommitMenuHost {
            is_scope_active: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, worktree, cx| {
                    app.upgrade().is_some_and(|app| {
                        app.read(cx).active_tab().is_some_and(|tab| {
                            let tab = tab.read(cx);
                            tab.id == tab_id && tab.active_worktree == worktree
                        })
                    })
                }
            }),
            commit_action_is_current: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, worktree, oid, cx| {
                    app.update(cx, |app, cx| {
                        app.commit_action_is_current(tab_id, worktree, oid, cx)
                    })
                    .unwrap_or(false)
                }
            }),
            custom_menu_commands: std::rc::Rc::new({
                let app = app.clone();
                move |cx| {
                    app.upgrade()
                        .map(|app| app.read(cx).custom_menu_commands())
                        .unwrap_or_default()
                }
            }),
            run_commit_operation: std::rc::Rc::new({
                let app = app.clone();
                move |tab, oid, action, cx| {
                    app.update(cx, |app, cx| app.run_commit_operation(tab, oid, action, cx))
                        .unwrap_or(false)
                }
            }),
            abort_rebase: std::rc::Rc::new({
                let app = app.clone();
                move |tab, cx| {
                    app.update(cx, |app, cx| app.abort_rebase(tab, cx)).ok();
                }
            }),
            continue_rebase: std::rc::Rc::new({
                let app = app.clone();
                move |tab, cx| {
                    app.update(cx, |app, cx| app.continue_rebase_tab(tab, cx))
                        .ok();
                }
            }),
            skip_rebase: std::rc::Rc::new({
                let app = app.clone();
                move |tab, cx| {
                    app.update(cx, |app, cx| app.skip_rebase_tab(tab, cx)).ok();
                }
            }),
            open_interactive_rebase: std::rc::Rc::new({
                let app = app.clone();
                move |tab, base_oid, window, cx| {
                    app.update(cx, |app, cx| {
                        app.open_interactive_rebase(tab, base_oid, window, cx)
                    })
                    .ok();
                }
            }),
            start_bisect_good: std::rc::Rc::new({
                let app = app.clone();
                move |tab, good_oid, cx| {
                    app.update(cx, |app, cx| app.start_bisect_good(tab, good_oid, cx))
                        .ok();
                }
            }),
            delete_tag: std::rc::Rc::new({
                let app = app.clone();
                move |tab, tag, cx| {
                    app.update(cx, |app, cx| app.delete_local_tag_tab(tab, tag, cx))
                        .ok();
                }
            }),
            delete_remote_tag: std::rc::Rc::new({
                let app = app.clone();
                move |tab, remote, tag, cx| {
                    app.update(cx, |app, cx| {
                        app.delete_remote_tag_tab(tab, remote, tag, cx)
                    })
                    .ok();
                }
            }),
            delete_tag_everywhere: std::rc::Rc::new({
                let app = app.clone();
                move |tab, remote, tag, cx| {
                    app.update(cx, |app, cx| {
                        app.delete_tag_everywhere_tab(tab, remote, tag, cx)
                    })
                    .ok();
                }
            }),
            append_copy_patch_menu: std::rc::Rc::new({
                let app = app.clone();
                move |tab, commit, preferred_branch, menu, cx| {
                    let mut menu_slot = Some(menu);
                    if let Ok(updated) = app.update(cx, |app, cx| {
                        app.commit_copy_patch_menu(
                            tab,
                            commit,
                            preferred_branch,
                            menu_slot.take().unwrap(),
                            cx,
                        )
                    }) {
                        updated
                    } else {
                        menu_slot.take().unwrap()
                    }
                }
            }),
            append_compare_menu: std::rc::Rc::new({
                let app = app.clone();
                move |tab, commit, menu, cx| {
                    let mut menu_slot = Some(menu);
                    if let Ok(updated) = app.update(cx, |app, cx| {
                        app.commit_compare_menu(tab, commit, menu_slot.take().unwrap(), cx)
                    }) {
                        updated
                    } else {
                        menu_slot.take().unwrap()
                    }
                }
            }),
            open_author_activity: std::rc::Rc::new({
                let app = app.clone();
                move |email, name, window, cx| {
                    let target = githunk_activity::ActivityLaunchTarget::Author { email, name };
                    app.update(cx, |app, cx| {
                        app.open_activity(Some(target), window, cx);
                    })
                    .ok();
                }
            }),
            run_custom_command: std::rc::Rc::new({
                let app = app.clone();
                move |tab, command, oid, cx| {
                    app.update(cx, |app, cx| app.run_custom_command(tab, command, oid, cx))
                        .ok();
                }
            }),
            add_solo_targets: std::rc::Rc::new({
                let app = app.clone();
                move |tab, targets, cx| {
                    app.update(cx, |app, cx| app.add_solo_targets(tab, targets, cx))
                        .ok();
                }
            }),
            clear_history_visibility: std::rc::Rc::new({
                let app = app.clone();
                move |tab, cx| {
                    app.update(cx, |app, cx| app.clear_history_visibility(tab, cx))
                        .ok();
                }
            }),
            toggle_solo: std::rc::Rc::new({
                let app = app.clone();
                move |tab, target, cx| {
                    app.update(cx, |app, cx| app.toggle_solo(tab, target, cx))
                        .ok();
                }
            }),
            toggle_hide: std::rc::Rc::new({
                let app = app.clone();
                move |tab, target, cx| {
                    app.update(cx, |app, cx| app.toggle_hide(tab, target, cx))
                        .ok();
                }
            }),
            start_branch_review: std::rc::Rc::new({
                let app = app.clone();
                move |branch, compare_base, cx| {
                    let mode = if compare_base {
                        crate::app::review::BranchReviewMode::Base
                    } else {
                        crate::app::review::BranchReviewMode::Incremental
                    };
                    app.update(cx, |app, cx| app.start_branch_review(branch, mode, cx))
                        .ok();
                }
            }),
            clear_branch_bookmark: std::rc::Rc::new(move |branch, cx| {
                app.update(cx, |app, cx| app.clear_branch_bookmark(branch, cx))
                    .ok();
            }),
        }
    }

    pub(crate) fn sidebar_host(app: WeakEntity<Self>) -> ui::sidebar::SidebarHost {
        let commit_menu_host = Self::commit_menu_host(app.clone());
        ui::sidebar::SidebarHost {
            is_scope_active: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, worktree, cx| {
                    app.upgrade().is_some_and(|app| {
                        app.read(cx).active_tab().is_some_and(|tab| {
                            let tab = tab.read(cx);
                            tab.id == tab_id && tab.active_worktree == worktree
                        })
                    })
                }
            }),
            on_clear_search: std::rc::Rc::new({
                let app = app.clone();
                move |window, cx| {
                    app.update(cx, |app, cx| app.clear_sidebar_search(window, cx))
                        .ok();
                }
            }),
            on_set_search_options: std::rc::Rc::new({
                let app = app.clone();
                move |options, cx| {
                    app.update(cx, |app, cx| {
                        if let Some(tab) = app.active_tab() {
                            tab.update(cx, |tab, cx| {
                                tab.set_sidebar_search_options(options);
                                cx.notify();
                            });
                            app.sidebar_view.update(cx, |_, cx| cx.notify());
                            cx.notify();
                        }
                    })
                    .ok();
                }
            }),
            on_notify: std::rc::Rc::new({
                let app = app.clone();
                move |cx| {
                    app.update(cx, |_, cx| cx.notify()).ok();
                }
            }),
            on_run_git_action: std::rc::Rc::new({
                let app = app.clone();
                move |tab, action, worktree, window, cx| {
                    app.update(cx, |app, cx| {
                        app.run_sidebar_git_action(tab, action, worktree, window, cx);
                    })
                    .ok();
                }
            }),
            on_switch_worktree: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, path, cx| {
                    app.update(cx, |app, cx| app.switch_worktree(tab_id, path, cx))
                        .ok();
                }
            }),
            on_reveal_commit: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, oid, cx| {
                    app.update(cx, |app, cx| app.reveal_sidebar_commit(tab_id, oid, cx))
                        .ok();
                }
            }),
            on_reveal_searched_branch: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, oid, target, cx| {
                    app.update(cx, |app, cx| {
                        app.reveal_sidebar_searched_branch(tab_id, oid, target, cx);
                    })
                    .ok();
                }
            }),
            on_toggle_commit: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, oid, window, cx| {
                    app.update(cx, |app, cx| {
                        app.toggle_sidebar_commit(tab_id, oid, window, cx);
                    })
                    .ok();
                }
            }),
            on_enter_submodule: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, path, cx| {
                    app.update(cx, |app, cx| app.enter_submodule(tab_id, path, cx))
                        .ok();
                }
            }),
            on_open_repository: std::rc::Rc::new({
                let app = app.clone();
                move |path, cx| {
                    app.update(cx, |app, cx| app.open_repository(path, cx)).ok();
                }
            }),
            on_add_remote: std::rc::Rc::new({
                let app = app.clone();
                move |tab, name, fetch_url, push_url, cx| {
                    app.update(cx, |app, cx| {
                        app.add_remote(tab, name, fetch_url, push_url, cx);
                    })
                    .ok();
                }
            }),
            on_edit_remote: std::rc::Rc::new({
                let app = app.clone();
                move |tab, current_name, name, fetch_url, push_url, cx| {
                    app.update(cx, |app, cx| {
                        app.edit_remote(tab, current_name, name, fetch_url, push_url, cx);
                    })
                    .ok();
                }
            }),
            on_remove_remote: std::rc::Rc::new({
                let app = app.clone();
                move |tab, name, cx| {
                    app.update(cx, |app, cx| app.remove_remote(tab, name, cx))
                        .ok();
                }
            }),
            on_fetch_remote: std::rc::Rc::new({
                let app = app.clone();
                move |tab, name, cx| {
                    app.update(cx, |app, cx| app.fetch_remote(tab, name, cx))
                        .ok();
                }
            }),
            on_toggle_hide: std::rc::Rc::new({
                let app = app.clone();
                move |tab, target, cx| {
                    app.update(cx, |app, cx| app.toggle_hide(tab, target, cx))
                        .ok();
                }
            }),
            on_toggle_solo: std::rc::Rc::new({
                let app = app.clone();
                move |tab, target, cx| {
                    app.update(cx, |app, cx| app.toggle_solo(tab, target, cx))
                        .ok();
                }
            }),
            on_set_history_scope: std::rc::Rc::new({
                let app = app.clone();
                move |tab, mode, clear_visibility, cx| {
                    app.update(cx, |app, cx| {
                        app.set_history_scope_mode(tab, mode, clear_visibility, cx);
                    })
                    .ok();
                }
            }),
            commit_menu_host,
        }
    }
    pub(super) fn image_view_callbacks(app: WeakEntity<Self>) -> ui::ImageViewCallbacks {
        ui::ImageViewCallbacks {
            on_zoom_in: std::rc::Rc::new({
                let app = app.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_in();
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_zoom_out: std::rc::Rc::new({
                let app = app.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_out();
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_reset: std::rc::Rc::new({
                let app = app.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.reset();
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_wheel_zoom: std::rc::Rc::new({
                let app = app.clone();
                move |delta_y, _, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_by_wheel(delta_y);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_pinch_zoom: std::rc::Rc::new({
                let app = app.clone();
                move |delta, _, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_by_pinch(delta);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_drag_start: std::rc::Rc::new({
                let app = app.clone();
                move |x, y, _, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.start_drag(x, y);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_drag_move: std::rc::Rc::new({
                let app = app.clone();
                move |x, y, _, cx| {
                    app.update(cx, |app, cx| {
                        if app.file_tree_diff.image_view.update_drag(x, y) {
                            cx.notify();
                        }
                    })
                    .ok();
                }
            }),
            on_drag_end: std::rc::Rc::new(move |_, cx| {
                app.update(cx, |app, cx| {
                    if app.file_tree_diff.image_view.end_drag() {
                        cx.notify();
                    }
                })
                .ok();
            }),
        }
    }

    pub(super) fn prepare_code_search(
        &mut self,
        diff_state: &Entity<DiffState>,
        active_patch: Option<&str>,
        colors: gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> (
        Vec<gpui_kit::component::diff::DiffSpanHighlight>,
        Vec<gpui_kit::component::diff::DiffDecoration>,
        Vec<AnyElement>,
        bool,
    ) {
        let (diff_mode, selected_text, selected_side_hint, fp) = {
            let state = diff_state.read(cx);
            let diff_mode = if self.file_tree_diff.diff_blame_enabled {
                DiffMode::Unified
            } else {
                state.mode()
            };
            let selected_text = state.selected_text(cx);
            let selected_side_hint = state.selected_lines().map(|r| r.side());
            let fp = ui::files_fingerprint_fast(state.files(), active_patch);
            (diff_mode, selected_text, selected_side_hint, fp)
        };
        if self.search_inputs.diff_search.needs_sync(
            fp,
            diff_mode,
            &selected_text,
            selected_side_hint,
        ) {
            let diff_files = diff_state.read(cx).files().to_vec();
            self.search_inputs
                .diff_search
                .sync_for_files(fp, diff_mode, active_patch, &diff_files);
            self.search_inputs.diff_search.sync_selection_text(
                &selected_text,
                selected_side_hint,
                diff_mode,
                &diff_files,
            );
        }
        self.build_code_search_overlays(diff_mode, colors, cx)
    }

    pub(crate) fn build_code_search_overlays(
        &mut self,
        diff_mode: DiffMode,
        colors: gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> (
        Vec<gpui_kit::component::diff::DiffSpanHighlight>,
        Vec<gpui_kit::component::diff::DiffDecoration>,
        Vec<AnyElement>,
        bool,
    ) {
        let (spans, decos) = self.search_inputs.diff_search.build_highlights(colors);
        let (has_left, has_right) = self.search_inputs.diff_search.available_sides();
        let app_weak = cx.weak_entity();
        let overlays = ui::render_diff_search_overlays(
            ui::DiffSearchOverlayProps {
                split_mode: diff_mode == DiffMode::Split,
                has_left,
                has_right,
                left: ui::DiffSearchPaneProps {
                    open: self.search_inputs.diff_search.left.open,
                    input: self.search_inputs.diff_search_left_input.clone(),
                    options: self.search_inputs.diff_search.left.options,
                    match_count: self.search_inputs.diff_search.left.matches.len(),
                    active_index: self.search_inputs.diff_search.left.active_index,
                    regex_error: self.search_inputs.diff_search.left.regex_error.clone(),
                },
                right: ui::DiffSearchPaneProps {
                    open: self.search_inputs.diff_search.right.open,
                    input: self.search_inputs.diff_search_right_input.clone(),
                    options: self.search_inputs.diff_search.right.options,
                    match_count: self.search_inputs.diff_search.right.matches.len(),
                    active_index: self.search_inputs.diff_search.right.active_index,
                    regex_error: self.search_inputs.diff_search.right.regex_error.clone(),
                },
            },
            ui::DiffSearchBarCallbacks {
                on_toggle_case_sensitive: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search_case(side, cx))
                            .ok();
                    }
                }),
                on_toggle_whole_word: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search_word(side, cx))
                            .ok();
                    }
                }),
                on_toggle_regex: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search_regex(side, cx))
                            .ok();
                    }
                }),
                on_step: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, forward, _, cx| {
                        app.update(cx, |app, cx| app.step_diff_search_side(side, forward, cx))
                            .ok();
                    }
                }),
                on_close: std::rc::Rc::new(move |side, window, cx| {
                    app_weak
                        .update(cx, |app, cx| app.close_diff_search_side(side, window, cx))
                        .ok();
                }),
            },
            colors,
        );
        (
            spans,
            decos,
            overlays,
            self.search_inputs.diff_search.is_any_open(),
        )
    }

    pub(super) fn code_pointer_callbacks(
        app_weak: gpui_kit::WeakEntity<Self>,
        on_context_menu: Option<ui::DiffCodeContextMenuCallback>,
    ) -> ui::CodePointerCallbacks {
        ui::CodePointerCallbacks {
            on_line_hover: std::rc::Rc::new({
                let app = app_weak.clone();
                move |pos, _, cx| {
                    let pos = pos.cloned();
                    app.update(cx, |app, _| app.record_diff_line_hover(pos.as_ref()))
                        .ok();
                }
            }),
            on_hover_exit: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, _| app.clear_hovered_code_line()).ok();
                }
            }),
            on_mouse_down: std::rc::Rc::new({
                let app = app_weak.clone();
                move |shift, _, cx| {
                    app.update(cx, |app, _| app.begin_code_text_drag(shift))
                        .ok();
                }
            }),
            on_mouse_up: std::rc::Rc::new(move |released_inside, window, cx| {
                app_weak
                    .update(cx, |app, cx| {
                        app.end_code_text_drag(released_inside, window, cx)
                    })
                    .ok();
            }),
            on_context_menu,
        }
    }
}

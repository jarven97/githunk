use super::*;

impl AppShell {
    pub fn open_full_file_history(&mut self, cx: &mut Context<Self>) {
        if !self.file_tree_diff.file_history_open {
            self.toggle_file_history(cx);
        } else {
            self.clear_file_history_range(cx);
        }
    }

    pub fn prepare_preview_context_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PreviewContextMenuSnapshot> {
        let tab = self.active_tab()?;
        if tab.read(cx).center_view() != CenterView::FilePreview {
            return None;
        }
        let path_buf = tab.read(cx).file_preview_path()?.to_path_buf();
        let path = path_buf.display().to_string();
        let can_open_default = self.host.capabilities().can_open_in_external_app
            && self
                .capabilities_for_origin(&tab.read(cx).origin)
                .supports_local_filesystem;

        if !self.file_tree_diff.diff_blame_enabled
            && let Some(editor) = self.file_tree_diff.file_preview_editor.clone()
        {
            editor.read(cx).focus_handle(cx).focus(window, cx);
            let (selected_text, selected_range, cursor_line, full_text) = {
                let state = editor.read(cx);
                (
                    state.selected_value().to_string(),
                    state.selected_range(),
                    state.cursor_position().line as usize + 1,
                    state.value(),
                )
            };
            let has_selection = !selected_text.is_empty() && !selected_range.is_empty();
            let (lo, hi) = if has_selection {
                byte_range_to_line_range(
                    full_text.as_ref(),
                    selected_range.start,
                    selected_range.end,
                )
            } else {
                let line = cursor_line.max(1);
                (line, line)
            };
            let normalized_range =
                Some(DiffLineRange::new(path.clone(), DiffSide::Modified, lo, hi));
            let range_label = Some(format_line_range_label(lo, hi));
            let line_ref = Some(format_line_reference(&path, lo, hi));
            let copy_text = if has_selection {
                Some(selected_text)
            } else {
                full_text
                    .lines()
                    .nth(lo.saturating_sub(1))
                    .map(str::to_string)
            };
            return Some(PreviewContextMenuSnapshot {
                path: Some(path),
                target: normalized_range,
                range_label,
                copy_text,
                copy_is_selection: has_selection,
                line_ref,
                can_open_default,
            });
        }

        let active_selection = self.active_code_selection_range(cx);
        let hovered = self
            .file_tree_diff
            .hovered_code_line
            .clone()
            .filter(|pos| pos.path() == path);
        let cursor = self.active_code_cursor(cx).filter(|pos| pos.path() == path);

        let context_target = resolve_context_menu_target(active_selection, hovered, cursor);
        if let Some(target) = context_target.as_ref()
            && !target.preserve_selection
        {
            let pos = DiffLinePosition::new(
                target.range.path(),
                DiffSide::Modified,
                target.range.start(),
            );
            self.set_code_cursor(pos, cx);
        }

        let normalized_range = context_target.as_ref().map(|t| {
            let lo = t.range.start().min(t.range.end()).max(1);
            let hi = t.range.start().max(t.range.end()).max(lo);
            DiffLineRange::new(path.clone(), DiffSide::Modified, lo, hi)
        });
        let range_label = normalized_range
            .as_ref()
            .map(|r| format_line_range_label(r.start(), r.end()));
        let line_ref = normalized_range
            .as_ref()
            .map(|r| format_line_reference(&path, r.start(), r.end()));

        let preview_text = tab.read(cx).file_preview().and_then(|p| match &p.content {
            githunk_core::RepoFilePreviewContent::Text { text, .. } => Some(text.clone()),
            _ => None,
        });
        let copy_text = normalized_range.as_ref().and_then(|r| {
            let text = preview_text.as_deref()?;
            let lo = r.start().saturating_sub(1);
            let hi = r.end().saturating_sub(1);
            let lines: Vec<&str> = text
                .lines()
                .enumerate()
                .filter(|(ix, _)| *ix >= lo && *ix <= hi)
                .map(|(_, line)| line)
                .collect();
            (!lines.is_empty()).then(|| lines.join("\n"))
        });

        Some(PreviewContextMenuSnapshot {
            path: Some(path),
            target: normalized_range,
            range_label,
            copy_text,
            copy_is_selection: false,
            line_ref,
            can_open_default,
        })
    }
}

pub fn byte_range_to_line_range(text: &str, start: usize, end: usize) -> (usize, usize) {
    let len = text.len();
    let start = start.min(len);
    let end = end.min(len).max(start);
    let mut start_floor = start;
    while start_floor > 0 && !text.is_char_boundary(start_floor) {
        start_floor -= 1;
    }
    let mut end_floor = end;
    while end_floor > 0 && !text.is_char_boundary(end_floor) {
        end_floor -= 1;
    }
    let start_line = text[..start_floor].bytes().filter(|&b| b == b'\n').count() + 1;
    let effective_end =
        if end_floor > start_floor && text.as_bytes().get(end_floor - 1) == Some(&b'\n') {
            end_floor - 1
        } else {
            end_floor
        };
    let end_line = text[..effective_end]
        .bytes()
        .filter(|&b| b == b'\n')
        .count()
        + 1;
    (start_line, end_line.max(start_line))
}

impl AppShell {
    pub fn populate_preview_context_menu(
        app_weak: gpui_kit::WeakEntity<Self>,
        mut menu: PopupMenu,
        snap: &PreviewContextMenuSnapshot,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let mut needs_sep = false;
        if let Some(copy_text) = snap.copy_text.clone() {
            let label = if snap.copy_is_selection {
                crate::t!("code_menu.copy").to_string()
            } else {
                crate::t!("code_menu.copy_line").to_string()
            };
            menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(copy_text.clone()));
            }));
            needs_sep = true;
        }
        if let Some(line_ref) = snap.line_ref.clone() {
            let text_for_clip = line_ref.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("code_menu.copy_line_ref", line_ref = &line_ref).to_string(),
                )
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                        text_for_clip.clone(),
                    ));
                }),
            );
            needs_sep = true;
        }
        if let Some(path) = snap.path.clone() {
            let path_buf = PathBuf::from(&path);
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("files.copy_path").to_string()).on_click(
                    move |_, _, cx| {
                        let p = path_buf.clone();
                        app.update(cx, |app, cx| app.copy_worktree_path(p, cx)).ok();
                    },
                ),
            );
            needs_sep = true;
        }
        if needs_sep {
            menu = menu.separator();
        }
        if let (Some(target), Some(label)) = (snap.target.as_ref(), snap.range_label.as_deref()) {
            let lo = target.start().min(target.end());
            let hi = target.start().max(target.end());
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("code_menu.view_line_history", range = label).to_string(),
                )
                .on_click(move |_, _, cx| {
                    app.update(cx, |app, cx| app.open_selection_history(lo, hi, cx))
                        .ok();
                }),
            );
        }
        {
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("code_menu.view_file_history").to_string()).on_click(
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.open_full_file_history(cx))
                            .ok();
                    },
                ),
            );
        }
        {
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("blame.toggle").to_string()).on_click(
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_blame(cx)).ok();
                    },
                ),
            );
        }
        if snap.can_open_default
            && let Some(path) = snap.path.clone()
        {
            menu = AppShell::append_open_with_menu_for_path(
                app_weak,
                menu,
                PathBuf::from(&path),
                true,
                window,
                cx,
            );
        }
        menu
    }

    pub fn prepare_blame_context_menu(
        &mut self,
        line_no: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<BlameContextMenuSnapshot> {
        let _diff_host_lease = self.lease_diff_host(cx);
        let path = self.active_code_file_path(cx)?;
        let pos = DiffLinePosition::new(path.clone(), DiffSide::Modified, line_no);
        self.set_code_cursor(pos, cx);
        self.file_tree_diff.blame_focus_handle.focus(window, cx);

        let key = self.active_blame_key(cx)?;
        let BlameCacheEntry::Loaded(file_blame) =
            self.file_tree_diff.blame_cache.peek(&key).cloned()?
        else {
            return None;
        };
        let line = file_blame.line(line_no)?;
        let prev_target = line.previous_oid.clone().map(|rev| {
            (
                line.previous_filename
                    .clone()
                    .unwrap_or_else(|| PathBuf::from(&path)),
                rev,
            )
        });

        let range_label = format_line_range_label(line_no, line_no);
        let active_diff_target = self
            .plugins
            .services()
            .get::<crate::plugin::WorkbenchDiffHostKey>()
            .and_then(|host| host.active_diff_context(cx))
            .map(|ctx| ctx.target);
        let menu_context = crate::plugin::CodeMenuContext {
            diff_selection_range_label: Some(range_label.clone()),
            diff_selection_available: true,
            diff_is_conflict: false,
            active_diff_target,
        };
        let plugin_items = self.code_context_menu_items(&menu_context, cx);
        let has_primary_plugin_item = plugin_items.iter().any(|item| item.primary_in_code_menu);

        Some(BlameContextMenuSnapshot {
            path: path.clone(),
            line_no,
            range_label,
            has_primary_plugin_item,
            line_text: line.content.clone(),
            line_ref: format_line_reference(&path, line_no, line_no),
            oid: line.oid,
            prev_target,
            plugin_items,
        })
    }

    pub fn build_blame_context_menu(
        &mut self,
        line_no: usize,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PopupMenu {
        let Some(snap) = self.prepare_blame_context_menu(line_no, window, cx) else {
            return menu;
        };
        Self::populate_blame_context_menu(cx.weak_entity(), menu, &snap)
    }

    pub fn populate_blame_context_menu(
        app_weak: gpui_kit::WeakEntity<Self>,
        mut menu: PopupMenu,
        snap: &BlameContextMenuSnapshot,
    ) -> PopupMenu {
        if !snap.plugin_items.is_empty() {
            for item in &snap.plugin_items {
                let app = app_weak.clone();
                let command_id = item.id.clone();
                let anchor = crate::plugin::DiffAnchor {
                    file_path: snap.path.clone(),
                    side: crate::plugin::DiffSide::Modified,
                    start_line: u32::try_from(snap.line_no).unwrap_or(u32::MAX),
                    end_line: u32::try_from(snap.line_no).unwrap_or(u32::MAX),
                };
                let excerpt = Some(snap.line_text.clone());
                menu = menu.item(PopupMenuItem::new(item.label.clone()).on_click(
                    move |_, window, cx| {
                        let cmd = command_id.clone();
                        let anchor = anchor.clone();
                        let excerpt = excerpt.clone();
                        app.update(cx, |app, cx| {
                            let handled = app.dispatch_plugin_diff_selection_action(
                                &cmd,
                                &anchor,
                                excerpt.as_deref(),
                                window,
                                cx,
                            );
                            if !handled {
                                app.execute_plugin_command(&cmd, window, cx);
                            }
                        })
                        .ok();
                    },
                ));
            }
            menu = menu.separator();
        }

        {
            let text = snap.line_text.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("code_menu.copy_line").to_string()).on_click(
                    move |_, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone()));
                    },
                ),
            );
        }
        {
            let line_ref = snap.line_ref.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("code_menu.copy_line_ref", line_ref = &line_ref).to_string(),
                )
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(line_ref.clone()));
                }),
            );
        }
        {
            let path = PathBuf::from(&snap.path);
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("files.copy_path").to_string()).on_click(
                    move |_, _, cx| {
                        let p = path.clone();
                        app.update(cx, |app, cx| app.copy_worktree_path(p, cx)).ok();
                    },
                ),
            );
        }

        menu = menu.separator();

        if let Some(oid) = snap.oid {
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("blame.open_commit").to_string()).on_click(
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.open_blame_commit(oid, cx))
                            .ok();
                    },
                ),
            );
        }
        if let Some((prev_path, prev_rev)) = snap.prev_target.clone() {
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("blame.annotate_previous").to_string()).on_click(
                    move |_, _, cx| {
                        let p = prev_path.clone();
                        let r = prev_rev.clone();
                        app.update(cx, |app, cx| app.annotate_previous_blame(p, r, cx))
                            .ok();
                    },
                ),
            );
        }
        {
            let line = snap.line_no;
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("code_menu.view_line_history", range = &snap.range_label).to_string(),
                )
                .on_click(move |_, _, cx| {
                    app.update(cx, |app, cx| app.open_selection_history(line, line, cx))
                        .ok();
                }),
            );
        }
        {
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("code_menu.view_file_history").to_string()).on_click(
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.open_full_file_history(cx))
                            .ok();
                    },
                ),
            );
        }
        {
            let app = app_weak;
            menu = menu.item(
                PopupMenuItem::new(crate::t!("code_menu.exit_blame").to_string()).on_click(
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_blame(cx)).ok();
                    },
                ),
            );
        }

        menu
    }

    pub fn prepare_conflict_context_menu(
        &mut self,
        target: ConflictLineMenuTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ConflictContextMenuSnapshot> {
        let _diff_host_lease = self.lease_diff_host(cx);
        let path = self.active_conflict_path(cx)?;
        self.conflict_click_line(target.side, target.line_no, window, cx);
        let busy = self
            .active_tab()
            .is_some_and(|tab| tab.read(cx).busy.is_some());
        let has_unresolved = self
            .file_tree_diff
            .conflict_model
            .as_ref()
            .is_some_and(|m| m.resolved_conflicts() < m.total_conflicts());
        let menu_context = crate::plugin::CodeMenuContext {
            diff_is_conflict: true,
            ..Default::default()
        };
        let selected_text = self.file_tree_diff.conflict_current_scroll.selected_text();
        let use_selection = !selected_text.is_empty()
            && self
                .file_tree_diff
                .conflict_current_scroll
                .selection_contains_line(target.side, target.line_no);
        let copy_text = if use_selection {
            selected_text
        } else {
            target.line_text
        };
        let plugin_items = self.code_context_menu_items(&menu_context, cx);
        Some(ConflictContextMenuSnapshot {
            path: path.clone(),
            line_no: target.line_no,
            copy_text,
            copy_is_selection: use_selection,
            line_ref: format_line_reference(&path, target.line_no, target.line_no),
            hunk_index: target.hunk_index,
            busy,
            has_unresolved,
            plugin_items,
        })
    }

    pub fn populate_conflict_context_menu(
        app_weak: gpui_kit::WeakEntity<Self>,
        diff_state: gpui_kit::Entity<githunk_diff::NativeDiffState>,
        mut menu: PopupMenu,
        snap: &ConflictContextMenuSnapshot,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        if let Some(hunk_ix) = snap.hunk_index
            && !snap.busy
        {
            for (label, choice) in [
                (
                    crate::t!("conflict.accept_current").to_string(),
                    ConflictHunkChoice::Current,
                ),
                (
                    crate::t!("conflict.accept_incoming").to_string(),
                    ConflictHunkChoice::Incoming,
                ),
                (
                    crate::t!("code_menu.accept_both_current_first").to_string(),
                    ConflictHunkChoice::BothCurrentFirst,
                ),
                (
                    crate::t!("code_menu.accept_both_incoming_first").to_string(),
                    ConflictHunkChoice::BothIncomingFirst,
                ),
            ] {
                let app = app_weak.clone();
                menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    app.update(cx, |app, cx| {
                        app.conflict_set_hunk_choice(hunk_ix, choice, window, cx);
                    })
                    .ok();
                }));
            }
            menu = menu.separator();
        }

        {
            let text = snap.copy_text.clone();
            let label = if snap.copy_is_selection {
                crate::t!("code_menu.copy").to_string()
            } else {
                crate::t!("code_menu.copy_line").to_string()
            };
            menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone()));
            }));
        }
        {
            let line_ref = snap.line_ref.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("code_menu.copy_line_ref", line_ref = &line_ref).to_string(),
                )
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(line_ref.clone()));
                }),
            );
        }
        {
            let path = PathBuf::from(&snap.path);
            let app = app_weak.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("files.copy_path").to_string()).on_click(
                    move |_, _, cx| {
                        let p = path.clone();
                        app.update(cx, |app, cx| app.copy_worktree_path(p, cx)).ok();
                    },
                ),
            );
        }

        menu = menu.separator();

        if snap.has_unresolved {
            let app = app_weak.clone();
            let diff_state = diff_state.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("code_menu.next_unresolved_conflict").to_string())
                    .on_click(move |_, _, cx| {
                        let ds = diff_state.clone();
                        app.update(cx, |app, cx| {
                            app.conflict_step_unresolved(&ds, true, cx);
                        })
                        .ok();
                    }),
            );
        }
        {
            menu = AppShell::append_open_with_menu_for_path(
                app_weak.clone(),
                menu,
                PathBuf::from(&snap.path),
                true,
                window,
                cx,
            );
        }
        if !snap.plugin_items.is_empty() {
            menu = menu.separator();
            for item in &snap.plugin_items {
                let app = app_weak.clone();
                let command_id = item.id.clone();
                menu = menu.item(PopupMenuItem::new(item.label.clone()).on_click(
                    move |_, window, cx| {
                        let cmd = command_id.clone();
                        app.update(cx, |app, cx| {
                            app.execute_plugin_command(&cmd, window, cx);
                        })
                        .ok();
                    },
                ));
            }
        }

        menu
    }
}

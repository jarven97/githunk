use super::*;

type FilePreviewEditorKey = (u64, PathBuf, PathBuf, u64, usize);

fn compute_preview_editor_key(
    tab_id: u64,
    worktree: &Path,
    path: &Path,
    text: &str,
) -> FilePreviewEditorKey {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.as_bytes().hash(&mut h);
    (
        tab_id,
        worktree.to_path_buf(),
        path.to_path_buf(),
        h.finish(),
        text.len(),
    )
}

fn is_same_preview_target(
    existing: Option<&FilePreviewEditorKey>,
    tab_id: u64,
    worktree: &Path,
    path: &Path,
) -> bool {
    existing.is_some_and(|(id, wt, p, _, _)| *id == tab_id && wt == worktree && p == path)
}

impl AppShell {
    pub fn reset_file_preview_edit_state(&mut self) {
        self.file_tree_diff.file_preview_editing = false;
        self.file_tree_diff.file_preview_dirty = false;
        self.file_tree_diff.file_preview_saving = false;
        self.file_tree_diff.file_preview_original_text.clear();
        self.file_tree_diff
            .file_preview_original_text
            .shrink_to_fit();
    }

    pub fn clear_file_preview_editor(&mut self) {
        if self.search_inputs.editor_search_target == EditorSearchTarget::FilePreview {
            self.search_inputs.editor_search_open = false;
            self.search_inputs.editor_search_target = EditorSearchTarget::None;
        }
        self.reset_file_preview_edit_state();
        self.file_tree_diff.file_preview_editor = None;
        self.file_tree_diff.file_preview_editor_key = None;
        self.file_tree_diff._file_preview_editor_subscription = None;
        self.file_tree_diff._file_preview_editor_change_subscription = None;
    }

    pub fn is_file_preview_editing(&self, cx: &App) -> bool {
        if !self.file_tree_diff.file_preview_editing {
            return false;
        }
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let tab_ref = tab.read(cx);
        if tab_ref.center_view() != CenterView::FilePreview {
            return false;
        }
        let Some(path) = tab_ref.file_preview_path() else {
            return false;
        };
        is_same_preview_target(
            self.file_tree_diff.file_preview_editor_key.as_ref(),
            tab_ref.id,
            &tab_ref.active_worktree,
            path,
        )
    }

    pub fn can_edit_active_file_preview(&self, cx: &App) -> bool {
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return false;
        };
        if bundle.capabilities.is_readonly {
            return false;
        }
        let tab_ref = tab.read(cx);
        if tab_ref.center_view() != CenterView::FilePreview || tab_ref.snapshot.is_none() {
            return false;
        }
        tab_ref.file_preview().is_some_and(|preview| {
            matches!(
                preview.content,
                githunk_core::RepoFilePreviewContent::Text { .. }
            )
        })
    }

    pub fn ensure_file_preview_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        if let Some(editor) = self.file_tree_diff.file_preview_editor.clone() {
            return editor;
        }
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false)
                .searchable(false)
                .context_menu(false)
        });
        let sub = cx.observe(&editor, |app, _, cx| {
            if app.is_showing_file_preview_editor(cx) {
                cx.notify();
            }
        });
        let change_sub = cx.subscribe(&editor, |app, input, event, cx| {
            if matches!(event, InputEvent::Change) && app.file_tree_diff.file_preview_editing {
                let current = input.read(cx).value();
                let next_dirty =
                    current.as_ref() != app.file_tree_diff.file_preview_original_text.as_str();
                if app.file_tree_diff.file_preview_dirty != next_dirty {
                    app.file_tree_diff.file_preview_dirty = next_dirty;
                    cx.notify();
                }
            }
        });
        self.file_tree_diff.file_preview_editor = Some(editor.clone());
        self.file_tree_diff._file_preview_editor_subscription = Some(sub);
        self.file_tree_diff._file_preview_editor_change_subscription = Some(change_sub);
        editor
    }

    pub fn sync_file_preview_editor_state(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<EditorState>> {
        if self.file_tree_diff.diff_blame_enabled {
            return None;
        }
        let tab = self.active_tab()?;
        let (tab_id, worktree, key, path, text) = {
            let tab_ref = tab.read(cx);
            if tab_ref.center_view() != CenterView::FilePreview {
                return None;
            }
            let preview = tab_ref.file_preview()?;
            match &preview.content {
                githunk_core::RepoFilePreviewContent::Text {
                    text, is_markdown, ..
                } if self.file_tree_diff.file_preview_editing
                    || !(*is_markdown && self.file_tree_diff.diff_markdown_preview) =>
                {
                    let key = compute_preview_editor_key(
                        tab_ref.id,
                        &tab_ref.active_worktree,
                        &preview.path,
                        text.as_str(),
                    );
                    (
                        tab_ref.id,
                        tab_ref.active_worktree.clone(),
                        key,
                        preview.path.clone(),
                        text.clone(),
                    )
                }
                _ => return None,
            }
        };
        let editor = self.ensure_file_preview_editor(window, cx);
        if self.file_tree_diff.file_preview_editing
            && is_same_preview_target(
                self.file_tree_diff.file_preview_editor_key.as_ref(),
                tab_id,
                &worktree,
                &path,
            )
        {
            // Keep the active edit buffer intact across background refreshes.
            return Some(editor);
        }
        if self.file_tree_diff.file_preview_editor_key.as_ref() != Some(&key) {
            self.reset_file_preview_edit_state();
            let lang = ui::detect_language(&path).unwrap_or_else(|| "plain".to_owned());
            let display_text = ensure_display_trailing_newline(text.as_str()).into_owned();
            editor.update(cx, |input, cx| {
                input.set_highlighter(lang, cx);
                input.set_value(display_text, window, cx);
            });
            self.file_tree_diff.file_preview_editor_key = Some(key);
        }
        Some(editor)
    }

    pub fn enter_file_preview_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_edit_active_file_preview(cx) {
            return;
        }
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((key, path, raw_text)) = ({
            let tab_ref = tab.read(cx);
            let preview = tab_ref.file_preview();
            preview.and_then(|preview| match &preview.content {
                githunk_core::RepoFilePreviewContent::Text { text, .. } => {
                    let key = compute_preview_editor_key(
                        tab_ref.id,
                        &tab_ref.active_worktree,
                        &preview.path,
                        text.as_str(),
                    );
                    Some((key, preview.path.clone(), text.as_ref().clone()))
                }
                _ => None,
            })
        }) else {
            return;
        };
        // Exit blame and rendered markdown views so the source editor is active.
        if self.file_tree_diff.diff_blame_enabled {
            self.reset_blame_view();
        }
        if self.file_tree_diff.diff_markdown_preview {
            self.file_tree_diff.diff_markdown_preview = false;
        }
        let editor = self.ensure_file_preview_editor(window, cx);
        let lang = ui::detect_language(&path).unwrap_or_else(|| "plain".to_owned());
        self.file_tree_diff.file_preview_editing = true;
        self.file_tree_diff.file_preview_dirty = false;
        self.file_tree_diff.file_preview_saving = false;
        self.file_tree_diff.file_preview_original_text = raw_text.clone();
        self.file_tree_diff.file_preview_editor_key = Some(key);
        editor.update(cx, |input, cx| {
            input.set_highlighter(lang, cx);
            // Load exact file bytes without synthetic trailing newline so saving preserves EOL fidelity.
            input.set_value(raw_text, window, cx);
        });
        let focus = editor.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn cancel_file_preview_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.file_tree_diff.file_preview_editing {
            return;
        }
        self.reset_file_preview_edit_state();
        self.file_tree_diff.file_preview_editor_key = None;
        let _ = self.sync_file_preview_editor_state(window, cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub fn save_active_file_preview_edit(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.is_file_preview_editing(cx) {
            return false;
        }
        if self.file_tree_diff.file_preview_saving {
            return true;
        }
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let Some((id, origin, context, worktree, path, encoding)) = ({
            let tab_ref = tab.read(cx);
            if tab_ref.center_view() != CenterView::FilePreview {
                None
            } else {
                let context = tab_ref.snapshot.as_ref().map(|s| s.context.clone());
                let path = tab_ref.file_preview_path().map(Path::to_path_buf);
                let encoding = tab_ref
                    .file_preview()
                    .map(|p| p.encoding)
                    .unwrap_or(githunk_core::TextEncoding::Utf8);
                context.zip(path).map(|(context, path)| {
                    (
                        tab_ref.id,
                        tab_ref.origin.clone(),
                        context,
                        tab_ref.active_worktree.clone(),
                        path,
                        encoding,
                    )
                })
            }
        }) else {
            return false;
        };
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            return false;
        };
        if bundle.capabilities.is_readonly {
            return false;
        }
        let Some(editor) = self.file_tree_diff.file_preview_editor.as_ref() else {
            return false;
        };
        let content = editor.read(cx).value().to_string();
        if !self.file_tree_diff.file_preview_dirty
            && content == self.file_tree_diff.file_preview_original_text
        {
            return true;
        }

        self.file_tree_diff.file_preview_saving = true;
        tab.update(cx, |tab, cx| {
            tab.error = None;
            cx.notify();
        });
        cx.notify();

        let started = Instant::now();
        let app = cx.weak_entity();
        let write_path = path.clone();
        let write_content = content.clone();
        cx.spawn(async move |_, cx| {
            let result = if matches!(
                encoding,
                githunk_core::TextEncoding::Auto | githunk_core::TextEncoding::Utf8
            ) {
                bundle
                    .write
                    .write_worktree_file(context, write_path, write_content)
                    .await
            } else {
                let encoded = githunk_core::encode_text(&write_content, encoding);
                bundle
                    .write
                    .write_worktree_file_bytes(context, write_path, encoded)
                    .await
            };
            let _ = app.update(cx, |app, cx| {
                let still_same_target = is_same_preview_target(
                    app.file_tree_diff.file_preview_editor_key.as_ref(),
                    id,
                    &worktree,
                    &path,
                );
                if still_same_target {
                    app.file_tree_diff.file_preview_saving = false;
                }
                let Some(current) = app.repository_tab(id, cx) else {
                    cx.notify();
                    return;
                };
                match result {
                    Ok(()) => {
                        app_log::timed(
                            "git",
                            "write-worktree-file",
                            path.display().to_string(),
                            started,
                        );
                        if app.file_tree_diff.file_preview_editing && still_same_target {
                            app.file_tree_diff.file_preview_original_text = content.clone();
                            app.file_tree_diff.file_preview_editor_key = Some(
                                compute_preview_editor_key(id, &worktree, &path, content.as_str()),
                            );
                            let current_now = app
                                .file_tree_diff
                                .file_preview_editor
                                .as_ref()
                                .map(|e| e.read(cx).value().to_string());
                            app.file_tree_diff.file_preview_dirty =
                                current_now.as_deref() != Some(content.as_str());
                        }
                        current.update(cx, |tab, cx| {
                            if tab.active_worktree == worktree {
                                tab.update_file_preview_text(&path, content);
                                tab.error = None;
                                tab.notice = Some(
                                    t!("preview.saved", path = path.display().to_string())
                                        .to_string(),
                                );
                                cx.notify();
                            }
                        });
                        app.suppress_watcher_after_internal_op();
                        app.refresh_tab_scoped(
                            current,
                            githunk_core::WatchScope::WORKTREE_FILES,
                            false,
                            cx,
                        );
                        cx.notify();
                    }
                    Err(error) => {
                        app_log::timed_level(
                            app_log::AppLogLevel::Error,
                            "git",
                            "write-worktree-file",
                            error.to_string(),
                            started,
                        );
                        current.update(cx, |tab, cx| {
                            if tab.active_worktree == worktree {
                                tab.error = Some(error.to_string());
                                cx.notify();
                            }
                        });
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        true
    }

    pub fn is_showing_file_preview_editor(&self, cx: &App) -> bool {
        if self.file_tree_diff.diff_blame_enabled {
            return false;
        }
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let tab_ref = tab.read(cx);
        if tab_ref.center_view() != CenterView::FilePreview {
            return false;
        }
        tab_ref.file_preview().is_some_and(|preview| {
            matches!(
                preview.content,
                githunk_core::RepoFilePreviewContent::Text { is_markdown, .. }
                    if self.file_tree_diff.file_preview_editing
                        || !(is_markdown && self.file_tree_diff.diff_markdown_preview)
            )
        })
    }

    pub fn file_preview_selected_line_range(&self, path: &str, cx: &App) -> Option<DiffLineRange> {
        let editor = self.file_tree_diff.file_preview_editor.as_ref()?;
        let state = editor.read(cx);
        let range = state.selected_range();
        if range.is_empty() {
            return None;
        }
        let text = state.value();
        let (lo, hi) = super::code_context_menu::byte_range_to_line_range(
            text.as_ref(),
            range.start,
            range.end,
        );
        Some(DiffLineRange::new(
            path.to_string(),
            DiffSide::Modified,
            lo,
            hi,
        ))
    }
}

#[cfg(test)]
mod file_preview_edit_tests {
    use std::path::Path;

    use super::{compute_preview_editor_key, is_same_preview_target};

    #[test]
    fn preview_editor_key_detects_content_changes_and_preserves_target_identity() {
        let wt = Path::new("/repo");
        let file = Path::new("src/main.rs");
        let k1 = compute_preview_editor_key(1, wt, file, "fn main() {}\n");
        let k2 = compute_preview_editor_key(1, wt, file, "fn main() { println!(\"hi\"); }\n");
        let k_other = compute_preview_editor_key(1, wt, Path::new("src/lib.rs"), "fn main() {}\n");

        assert_ne!(k1, k2);
        assert!(is_same_preview_target(Some(&k1), 1, wt, file));
        assert!(is_same_preview_target(Some(&k2), 1, wt, file));
        assert!(!is_same_preview_target(Some(&k1), 2, wt, file));
        assert!(!is_same_preview_target(
            Some(&k1),
            1,
            Path::new("/other"),
            file
        ));
        assert!(!is_same_preview_target(Some(&k_other), 1, wt, file));
        assert!(!is_same_preview_target(None, 1, wt, file));
    }
}

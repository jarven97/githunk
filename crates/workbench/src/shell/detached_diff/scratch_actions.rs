use std::path::PathBuf;
use std::time::Duration;

use githunk_core::compute_scratch_diff;
use githunk_diff::parse_unified_patch;
use gpui_kit::*;

use super::model::{CompareLanguage, ScratchSession, ScratchViewState};
use super::scratch_window::{SCRATCH_RECOMPUTE_DEBOUNCE_MS, ScratchCompareWindowView};

/// Decodes raw bytes from an external file loaded or dropped into Scratch
/// Compare using automatic text encoding detection (UTF-8, UTF-16, GB18030,
/// Big5, Shift_JIS, Windows-1252, etc.). Returns `None` for binary files.
pub(super) fn decode_scratch_file_bytes(bytes: &[u8]) -> Option<String> {
    githunk_core::decode_bytes(bytes, githunk_core::TextEncoding::Auto).map(|d| d.text)
}

impl ScratchCompareWindowView {
    pub fn new_scratch_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.next_session_id;
        self.next_session_id += 1;
        let session = ScratchSession::new(
            id,
            t!("compare.session_title", n = id).to_string(),
            t!("compare.left_pane").to_string(),
            t!("compare.right_pane").to_string(),
        );
        self.sessions.push(session);
        self.active_session = self.sessions.len() - 1;
        self.sync_editors_from_active_session(window, cx);
        let mode = self.diff_mode;
        self.diff_state.update(cx, |s, cx| {
            s.replace_files_with_options(Vec::new(), mode, None, Some(3), false, cx);
        });
        cx.notify();
    }

    pub fn select_scratch_session(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.sessions.len() || index == self.active_session {
            return;
        }
        self.active_session = index;
        self.sync_editors_from_active_session(window, cx);
        if self.active_session().view_state == ScratchViewState::Diff {
            self.schedule_scratch_recompute(true, cx);
        }
        cx.notify();
    }

    pub fn close_scratch_session(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.len() <= 1 || index >= self.sessions.len() {
            return;
        }
        self.sessions.remove(index);
        if self.active_session >= self.sessions.len() {
            self.active_session = self.sessions.len() - 1;
        }
        self.sync_editors_from_active_session(window, cx);
        if self.active_session().view_state == ScratchViewState::Diff {
            self.schedule_scratch_recompute(true, cx);
        }
        cx.notify();
    }

    pub fn sync_editors_from_active_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (left, right, lang) = {
            let s = self.active_session();
            (
                s.left_text.clone(),
                s.right_text.clone(),
                s.effective_syntax_lang(),
            )
        };
        self.syncing_editors = true;
        self.left_editor.update(cx, |ed, cx| {
            ed.set_highlighter(lang.clone(), cx);
            ed.set_value(left, window, cx);
        });
        self.right_editor.update(cx, |ed, cx| {
            ed.set_highlighter(lang, cx);
            ed.set_value(right, window, cx);
        });
        self.syncing_editors = false;
    }

    pub fn set_scratch_view_state(
        &mut self,
        next: ScratchViewState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_session().view_state == next {
            return;
        }
        self.active_session_mut().view_state = next;
        match next {
            ScratchViewState::Edit => {
                self.close_search(window, cx);
                self.sync_editors_from_active_session(window, cx);
            }
            ScratchViewState::Diff => {
                self.schedule_scratch_recompute(true, cx);
            }
        }
        cx.notify();
    }

    pub fn toggle_scratch_view_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.active_session().view_state {
            ScratchViewState::Edit => ScratchViewState::Diff,
            ScratchViewState::Diff => ScratchViewState::Edit,
        };
        self.set_scratch_view_state(next, window, cx);
    }

    pub fn cycle_scratch_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next_lang = self.active_session().language.next();
        self.set_scratch_language(next_lang, window, cx);
    }

    pub fn set_scratch_language(
        &mut self,
        lang: CompareLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_session_mut().language = lang;
        self.active_session_mut().mark_dirty();
        let syntax = self.active_session().effective_syntax_lang();
        self.left_editor
            .update(cx, |ed, cx| ed.set_highlighter(syntax.clone(), cx));
        self.right_editor
            .update(cx, |ed, cx| ed.set_highlighter(syntax, cx));
        let _ = window;
        if self.active_session().view_state == ScratchViewState::Diff {
            self.schedule_scratch_recompute(true, cx);
        }
        cx.notify();
    }

    pub fn toggle_scratch_format_json(&mut self, cx: &mut Context<Self>) {
        let session = self.active_session_mut();
        session.options.format_json = !session.options.format_json;
        if !session.options.format_json {
            session.options.sort_json_keys = false;
        }
        session.mark_dirty();
        self.schedule_scratch_recompute(true, cx);
        cx.notify();
    }

    pub fn toggle_scratch_sort_keys(&mut self, cx: &mut Context<Self>) {
        let session = self.active_session_mut();
        session.options.sort_json_keys = !session.options.sort_json_keys;
        if session.options.sort_json_keys {
            session.options.format_json = true;
        }
        session.mark_dirty();
        self.schedule_scratch_recompute(true, cx);
        cx.notify();
    }

    pub fn toggle_scratch_ignore_whitespace(&mut self, cx: &mut Context<Self>) {
        let session = self.active_session_mut();
        session.options.ignore_whitespace = !session.options.ignore_whitespace;
        session.mark_dirty();
        self.schedule_scratch_recompute(true, cx);
        cx.notify();
    }

    pub fn swap_scratch_sides(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.active_session_mut();
        std::mem::swap(&mut session.left_text, &mut session.right_text);
        std::mem::swap(&mut session.left_label, &mut session.right_label);
        session.mark_dirty();
        self.sync_editors_from_active_session(window, cx);
        if self.active_session().view_state == ScratchViewState::Diff {
            self.schedule_scratch_recompute(true, cx);
        }
        cx.notify();
    }

    pub fn clear_scratch_side(
        &mut self,
        is_left: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.active_session_mut();
        if is_left {
            session.left_text.clear();
            session.left_label = t!("compare.left_pane").to_string();
            session.left_json_error = None;
        } else {
            session.right_text.clear();
            session.right_label = t!("compare.right_pane").to_string();
            session.right_json_error = None;
        }
        session.mark_dirty();
        self.sync_editors_from_active_session(window, cx);
        if self.active_session().view_state == ScratchViewState::Diff {
            self.schedule_scratch_recompute(true, cx);
        }
        cx.notify();
    }

    pub fn copy_scratch_side(&self, is_left: bool, cx: &mut Context<Self>) {
        let session = self.active_session();
        let text = if is_left {
            &session.left_text
        } else {
            &session.right_text
        };
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        }
    }

    pub fn save_scratch_side(
        &mut self,
        is_left: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(not(target_family = "wasm"))]
        {
            let session = self.active_session();
            let text = if is_left {
                session.left_text.clone()
            } else {
                session.right_text.clone()
            };
            if text.is_empty() {
                return;
            }
            let suggested_name = {
                let raw = if is_left {
                    &session.left_label
                } else {
                    &session.right_label
                };
                if std::path::Path::new(raw).extension().is_some() {
                    raw.clone()
                } else {
                    session.effective_filename()
                }
            };
            let initial_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let prompt = cx.prompt_for_new_path(&initial_dir, Some(&suggested_name));
            let _ = window;
            cx.spawn(async move |_, cx| {
                let Ok(Ok(Some(dest))) = prompt.await else {
                    return;
                };
                let _ = cx
                    .background_executor()
                    .spawn(async move { std::fs::write(&dest, text.as_bytes()) })
                    .await;
            })
            .detach();
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = (is_left, window, cx);
        }
    }

    pub fn step_scratch_hunk(&mut self, next: bool, cx: &mut Context<Self>) -> bool {
        let moved = self
            .diff_state
            .update(cx, |state, cx| state.scroll_to_hunk(next, cx));
        if moved {
            cx.notify();
        }
        moved
    }

    pub fn can_copy_scratch_patch(&self) -> bool {
        let s = self.active_session();
        !s.diff_patch.is_empty() && !s.options.format_json && !s.options.sort_json_keys
    }

    pub fn paste_scratch_side(
        &mut self,
        is_left: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        self.set_scratch_side_text(is_left, None, text, window, cx);
        self.auto_enter_diff_if_both_populated(window, cx);
    }

    pub(super) fn auto_enter_diff_if_both_populated(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ready = {
            let s = self.active_session();
            s.view_state == ScratchViewState::Edit
                && !s.left_text.is_empty()
                && !s.right_text.is_empty()
        };
        if ready {
            self.set_scratch_view_state(ScratchViewState::Diff, window, cx);
        }
    }

    pub fn set_scratch_side_text(
        &mut self,
        is_left: bool,
        label: Option<String>,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.active_session_mut();
        if is_left {
            session.left_text = text;
            if let Some(lbl) = label {
                session.left_label = lbl;
            }
        } else {
            session.right_text = text;
            if let Some(lbl) = label {
                session.right_label = lbl;
            }
        }
        session.mark_dirty();
        self.sync_editors_from_active_session(window, cx);
        if self.active_session().view_state == ScratchViewState::Diff {
            self.schedule_scratch_recompute(true, cx);
        }
        cx.notify();
    }

    pub fn pick_file_for_side(
        &mut self,
        is_left: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(not(target_family = "wasm"))]
        {
            let prompt = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(t!("compare.open_file").to_string().into()),
            });
            let view = cx.weak_entity();
            let window_handle = window.window_handle();
            cx.spawn(async move |_, cx| {
                let Ok(Ok(Some(paths))) = prompt.await else {
                    return;
                };
                let Some(path) = paths.into_iter().next() else {
                    return;
                };
                let content = cx
                    .background_executor()
                    .spawn(async move {
                        let bytes = std::fs::read(&path).ok()?;
                        let text = decode_scratch_file_bytes(&bytes)?;
                        Some((path, text))
                    })
                    .await;
                if let Some((path, text)) = content {
                    let label = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    let _ = window_handle.update(cx, |_, win, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.set_scratch_side_text(is_left, Some(label), text, win, cx);
                            view.auto_enter_diff_if_both_populated(win, cx);
                        });
                    });
                }
            })
            .detach();
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = (is_left, window, cx);
        }
    }

    pub fn handle_dropped_paths(
        &mut self,
        paths: &ExternalPaths,
        is_left_hint: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(not(target_family = "wasm"))]
        {
            let dropped: Vec<PathBuf> = paths.paths().to_vec();
            if dropped.is_empty() {
                return;
            }
            let view = cx.weak_entity();
            let window_handle = window.window_handle();
            cx.spawn(async move |_, cx| {
                let loaded: Vec<(String, String)> = cx
                    .background_executor()
                    .spawn(async move {
                        dropped
                            .into_iter()
                            .take(2)
                            .filter_map(|p| {
                                let bytes = std::fs::read(&p).ok()?;
                                let text = decode_scratch_file_bytes(&bytes)?;
                                let label = p
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| p.display().to_string());
                                Some((label, text))
                            })
                            .collect()
                    })
                    .await;
                if loaded.is_empty() {
                    return;
                }
                let _ = window_handle.update(cx, |_, win, cx| {
                    let _ = view.update(cx, |view, cx| {
                        if loaded.len() >= 2 {
                            let (l_label, l_text) = loaded[0].clone();
                            let (r_label, r_text) = loaded[1].clone();
                            let s = view.active_session_mut();
                            s.left_label = l_label;
                            s.left_text = l_text;
                            s.right_label = r_label;
                            s.right_text = r_text;
                            s.mark_dirty();
                            view.sync_editors_from_active_session(win, cx);
                            view.set_scratch_view_state(ScratchViewState::Diff, win, cx);
                        } else {
                            let (label, text) = loaded[0].clone();
                            view.set_scratch_side_text(is_left_hint, Some(label), text, win, cx);
                            view.auto_enter_diff_if_both_populated(win, cx);
                        }
                    });
                });
            })
            .detach();
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = (paths, is_left_hint, window, cx);
        }
    }

    pub fn schedule_scratch_recompute(&mut self, immediate: bool, cx: &mut Context<Self>) {
        self.compute_task_gen = self.compute_task_gen.wrapping_add(1);
        let task_gen = self.compute_task_gen;
        let session_id = self.active_session().id;
        let filename = self.active_session().effective_filename();
        let left = self.active_session().left_text.clone();
        let right = self.active_session().right_text.clone();
        let options = self.active_session().options;
        let dirty_gen = self.active_session().dirty_generation;

        if immediate || cfg!(any(test, feature = "test-support")) {
            if let Ok(result) = compute_scratch_diff(
                std::path::Path::new(&filename),
                left.as_bytes(),
                right.as_bytes(),
                options,
            ) {
                let files = parse_unified_patch(&result.file_diff.patch);
                self.apply_scratch_compute_result(session_id, dirty_gen, result, files, cx);
            }
            return;
        }

        cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(SCRATCH_RECOMPUTE_DEBOUNCE_MS))
                .await;
            let computed = cx
                .background_executor()
                .spawn(async move {
                    let result = compute_scratch_diff(
                        std::path::Path::new(&filename),
                        left.as_bytes(),
                        right.as_bytes(),
                        options,
                    )
                    .ok()?;
                    let files = parse_unified_patch(&result.file_diff.patch);
                    Some((result, files))
                })
                .await;
            if let Some((result, files)) = computed {
                let _ = view.update(cx, |view, cx| {
                    if view.compute_task_gen == task_gen {
                        view.apply_scratch_compute_result(session_id, dirty_gen, result, files, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn apply_scratch_compute_result(
        &mut self,
        session_id: u64,
        dirty_gen: u64,
        result: githunk_core::ScratchCompareResult,
        files: Vec<githunk_diff::DiffDocumentFile>,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.sessions.iter().position(|s| s.id == session_id) else {
            return;
        };
        let identical = result.file_diff.added == 0
            && result.file_diff.removed == 0
            && !result.file_diff.patch.contains("@@");
        let session = &mut self.sessions[idx];
        session.diff_patch = result.file_diff.patch;
        session.added = result.file_diff.added;
        session.removed = result.file_diff.removed;
        session.left_json_error = result.left_json_error;
        session.right_json_error = result.right_json_error;
        session.identical = identical;
        session.computed_generation = dirty_gen;

        if idx == self.active_session {
            let mode = self.diff_mode;
            let expand_all = self.full_context;
            let ctx_lines = if expand_all { None } else { Some(3) };
            let inline_unit = Some(githunk_diff::DiffInlineUnit::Word);
            self.diff_state.update(cx, |state, cx| {
                state.replace_files_preserving_scroll_with_options(
                    files,
                    mode,
                    inline_unit,
                    ctx_lines,
                    expand_all,
                    cx,
                );
                state.clear_syntax_highlighter(cx);
            });
            if self.search.open {
                let patch = self.active_session().diff_patch.clone();
                self.search.recompute(&self.diff_state, &patch, cx);
            }
        }
        cx.notify();
    }
}

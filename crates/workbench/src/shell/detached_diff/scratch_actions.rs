#[cfg(not(target_family = "wasm"))]
use std::path::PathBuf;
use std::sync::Arc;

use githunk_core::format_json_text;
use githunk_diff::{DiffSide, build_unified_patch_from_texts};
use gpui_kit::*;

use super::model::{CompareLanguage, ScratchSession};
use super::scratch_window::ScratchCompareWindowView;

/// Decodes raw bytes from an external file loaded or dropped into Scratch
/// Compare using automatic text encoding detection (UTF-8, UTF-16, GB18030,
/// Big5, Shift_JIS, Windows-1252, etc.). Returns `None` for binary files.
#[cfg(not(target_family = "wasm"))]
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
        self.sync_diff_state_from_active_session(false, true, cx);
        self.focus_pane(DiffSide::Original, window, cx);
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
        self.sync_diff_state_from_active_session(false, true, cx);
        let diff_focus = self.diff_state.read(cx).focus_handle().clone();
        diff_focus.focus(window, cx);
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
        self.sync_diff_state_from_active_session(false, true, cx);
        let diff_focus = self.diff_state.read(cx).focus_handle().clone();
        diff_focus.focus(window, cx);
        cx.notify();
    }

    pub fn focus_pane(&mut self, side: DiffSide, window: &mut Window, cx: &mut Context<Self>) {
        self.diff_state.update(cx, |state, cx| {
            state.focus_editable_side(side, Some(1), Some(0), cx);
        });
        let diff_focus = self.diff_state.read(cx).focus_handle().clone();
        diff_focus.focus(window, cx);
    }

    pub(super) fn sync_diff_state_from_active_session(
        &mut self,
        record_undo: bool,
        reset_history: bool,
        cx: &mut Context<Self>,
    ) {
        let (filename, left, right, syntax_lang, ignore_ws) = {
            let s = self.active_session();
            let lang = s.effective_syntax_lang();
            let opt_lang = if lang == "plain" { None } else { Some(lang) };
            (
                s.effective_filename(),
                s.left_text.clone(),
                s.right_text.clone(),
                opt_lang,
                s.ignore_whitespace,
            )
        };
        self.diff_state.update(cx, |state, cx| {
            state.set_editable_texts(
                filename,
                left,
                right,
                syntax_lang,
                ignore_ws,
                record_undo,
                reset_history,
                cx,
            );
        });
        self.refresh_active_session_summary(cx);
    }

    pub(super) fn refresh_active_session_summary(&mut self, cx: &mut Context<Self>) {
        const ASYNC_SCRATCH_PATCH_BYTES: usize = 64 * 1024;
        let (added, removed) = self
            .diff_state
            .read(cx)
            .files()
            .first()
            .map(|f| (f.added, f.removed))
            .unwrap_or((0, 0));
        let (session_id, filename, left, right) = {
            let s = self.active_session();
            (
                s.id,
                s.effective_filename(),
                s.left_text.clone(),
                s.right_text.clone(),
            )
        };
        {
            let session = self.active_session_mut();
            session.added = added;
            session.removed = removed;
            session.identical = added == 0 && removed == 0;
        }
        if !cfg!(any(test, feature = "test-support"))
            && left.len() + right.len() > ASYNC_SCRATCH_PATCH_BYTES
        {
            let view = cx.weak_entity();
            let left_len = left.len();
            let right_len = right.len();
            cx.spawn(async move |_, cx| {
                let patch =
                    crate::shell::run_on_compute_pool(cx.background_executor(), move || {
                        build_unified_patch_from_texts(&filename, &left, &right)
                    })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    if let Some(session) = view.sessions.iter_mut().find(|s| s.id == session_id)
                        && session.left_text.len() == left_len
                        && session.right_text.len() == right_len
                    {
                        session.diff_patch = Arc::new(patch);
                        if view.search.open && view.active_session().id == session_id {
                            let patch_arc = view.active_session().diff_patch.clone();
                            view.search.recompute(&view.diff_state, &patch_arc, cx);
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        let patch = build_unified_patch_from_texts(&filename, &left, &right);
        self.active_session_mut().diff_patch = Arc::new(patch);

        if self.search.open {
            let patch_arc = self.active_session().diff_patch.clone();
            self.search.recompute(&self.diff_state, &patch_arc, cx);
        }
    }

    pub fn cycle_scratch_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next_lang = self.active_session().language.next();
        self.set_scratch_language(next_lang, window, cx);
    }

    pub fn set_scratch_language(
        &mut self,
        lang: CompareLanguage,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_session_mut().language = lang;
        self.sync_diff_state_from_active_session(false, false, cx);
        cx.notify();
    }

    /// Formats both non-empty panes as pretty-printed JSON (optionally sorting
    /// object keys). Records an undo snapshot on modified sides so `Cmd+Z`
    /// reverts the formatting cleanly.
    pub fn format_scratch_json(&mut self, sort_keys: bool, cx: &mut Context<Self>) {
        const ASYNC_JSON_FORMAT_BYTES: usize = 64 * 1024;
        let (session_id, left, right) = {
            let s = self.active_session();
            (s.id, s.left_text.clone(), s.right_text.clone())
        };
        if !cfg!(any(test, feature = "test-support"))
            && left.len() + right.len() > ASYNC_JSON_FORMAT_BYTES
        {
            let view = cx.weak_entity();
            cx.spawn(async move |_, cx| {
                let (left_res, right_res) =
                    crate::shell::run_on_compute_pool(cx.background_executor(), move || {
                        let l =
                            (!left.trim().is_empty()).then(|| format_json_text(&left, sort_keys));
                        let r =
                            (!right.trim().is_empty()).then(|| format_json_text(&right, sort_keys));
                        (l, r)
                    })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    if view.active_session().id != session_id {
                        return;
                    }
                    view.apply_formatted_json_results(left_res, right_res, cx);
                });
            })
            .detach();
            return;
        }
        let left_res = (!left.trim().is_empty()).then(|| format_json_text(&left, sort_keys));
        let right_res = (!right.trim().is_empty()).then(|| format_json_text(&right, sort_keys));
        self.apply_formatted_json_results(left_res, right_res, cx);
    }

    fn apply_formatted_json_results(
        &mut self,
        left_res: Option<Result<String, githunk_core::JsonErrorLocation>>,
        right_res: Option<Result<String, githunk_core::JsonErrorLocation>>,
        cx: &mut Context<Self>,
    ) {
        let mut formatted_any = false;
        {
            let session = self.active_session_mut();
            match left_res {
                Some(Ok(formatted)) => {
                    session.left_text = formatted;
                    session.left_json_error = None;
                    formatted_any = true;
                }
                Some(Err(err)) => {
                    session.left_json_error = Some(err);
                }
                None => {
                    session.left_json_error = None;
                }
            }
            match right_res {
                Some(Ok(formatted)) => {
                    session.right_text = formatted;
                    session.right_json_error = None;
                    formatted_any = true;
                }
                Some(Err(err)) => {
                    session.right_json_error = Some(err);
                }
                None => {
                    session.right_json_error = None;
                }
            }
            if formatted_any && session.language == CompareLanguage::Auto {
                session.language = CompareLanguage::Json;
            }
        }
        self.sync_diff_state_from_active_session(true, false, cx);
        cx.notify();
    }

    pub fn toggle_scratch_ignore_whitespace(&mut self, cx: &mut Context<Self>) {
        let session = self.active_session_mut();
        session.ignore_whitespace = !session.ignore_whitespace;
        self.sync_diff_state_from_active_session(false, false, cx);
        cx.notify();
    }

    pub fn swap_scratch_sides(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let session = self.active_session_mut();
        std::mem::swap(&mut session.left_text, &mut session.right_text);
        std::mem::swap(&mut session.left_label, &mut session.right_label);
        std::mem::swap(&mut session.left_json_error, &mut session.right_json_error);
        self.sync_diff_state_from_active_session(true, false, cx);
        cx.notify();
    }

    pub fn clear_scratch_side(
        &mut self,
        is_left: bool,
        _window: &mut Window,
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
        self.sync_diff_state_from_active_session(true, false, cx);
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
        !self.active_session().diff_patch.is_empty()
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
            session.left_json_error = None;
            if let Some(lbl) = label {
                session.left_label = lbl;
            }
        } else {
            session.right_text = text;
            session.right_json_error = None;
            if let Some(lbl) = label {
                session.right_label = lbl;
            }
        }
        self.sync_diff_state_from_active_session(true, false, cx);
        let side = if is_left {
            DiffSide::Original
        } else {
            DiffSide::Modified
        };
        self.focus_pane(side, window, cx);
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
                            s.left_json_error = None;
                            s.right_label = r_label;
                            s.right_text = r_text;
                            s.right_json_error = None;
                            view.sync_diff_state_from_active_session(true, false, cx);
                            view.focus_pane(DiffSide::Original, win, cx);
                            cx.notify();
                        } else {
                            let (label, text) = loaded[0].clone();
                            view.set_scratch_side_text(is_left_hint, Some(label), text, win, cx);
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
}

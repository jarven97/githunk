use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_core::{CompareTransformOptions, JsonErrorLocation, transform_full_patch};
use githunk_diff::{
    DiffMode, NativeDiffEvent as DiffEvent, NativeDiffState as DiffState, parse_unified_patch,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{EditorState, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::shell::AppShell;
use crate::shell_ui as ui;

use super::model::{
    COMPARE_TAB_PLUGIN_ID, DetachedDiffMode, DetachedRepoSnapshot, ScratchSession, ScratchViewState,
};

pub(super) const SCRATCH_RECOMPUTE_DEBOUNCE_MS: u64 = 120;

pub struct DetachedDiffWindowView {
    pub(super) app: WeakEntity<AppShell>,
    pub(super) focus_handle: FocusHandle,
    pub(super) is_native_window: bool,
    pub(super) mode: DetachedDiffMode,
    pub(super) follow: bool,
    pub(super) drawer_open: bool,

    // Repository diff mode state
    pub(super) repo_snapshot: Option<DetachedRepoSnapshot>,
    pub(super) repo_diff_state: Entity<DiffState>,
    pub(super) repo_active_hunk_index: usize,
    pub(super) repo_json_format: bool,
    pub(super) repo_json_sort_keys: bool,
    pub(super) repo_json_error_before: Option<JsonErrorLocation>,
    pub(super) repo_json_error_after: Option<JsonErrorLocation>,
    pub(super) repo_rendered_patch: Arc<String>,
    pub(super) repo_diff_mode: DiffMode,
    pub(super) repo_full_context: bool,
    repo_last_content_key: Option<(u64, Option<PathBuf>, u64, bool, bool)>,

    // Scratch compare mode state
    pub(super) sessions: Vec<ScratchSession>,
    pub(super) active_session: usize,
    pub(super) next_session_id: u64,
    pub(super) scratch_diff_state: Entity<DiffState>,
    pub(super) left_editor: Entity<EditorState>,
    pub(super) right_editor: Entity<EditorState>,
    pub(super) syncing_editors: bool,
    pub(super) compute_task_gen: u64,

    // Local Cmd+F search state (isolated from main window)
    pub(super) search_open: bool,
    pub(super) search_input: Entity<InputState>,
    pub(super) search_state: ui::DiffSearchState,

    _subscriptions: Vec<Subscription>,
}

impl DetachedDiffWindowView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        app: WeakEntity<AppShell>,
        initial_mode: DetachedDiffMode,
        initial_snapshot: Option<DetachedRepoSnapshot>,
        initial_diff_mode: DiffMode,
        initial_full_context: bool,
        is_native_window: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let repo_diff_state =
            cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(initial_diff_mode));
        let scratch_diff_state =
            cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(initial_diff_mode));
        let left_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false)
                .searchable(false)
                .context_menu(false)
        });
        let right_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false)
                .searchable(false)
                .context_menu(false)
        });
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("diff.search_placeholder").to_string())
        });

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe(&left_editor, |view, input, event, cx| {
            if matches!(event, InputEvent::Change) && !view.syncing_editors {
                let text = input.read(cx).value().to_string();
                if let Some(session) = view.sessions.get_mut(view.active_session)
                    && session.left_text != text
                {
                    session.left_text = text;
                    session.mark_dirty();
                    if session.view_state == ScratchViewState::Diff {
                        view.schedule_scratch_recompute(false, cx);
                    }
                    cx.notify();
                }
            }
        }));
        subscriptions.push(cx.subscribe(&right_editor, |view, input, event, cx| {
            if matches!(event, InputEvent::Change) && !view.syncing_editors {
                let text = input.read(cx).value().to_string();
                if let Some(session) = view.sessions.get_mut(view.active_session)
                    && session.right_text != text
                {
                    session.right_text = text;
                    session.mark_dirty();
                    if session.view_state == ScratchViewState::Diff {
                        view.schedule_scratch_recompute(false, cx);
                    }
                    cx.notify();
                }
            }
        }));
        subscriptions.push(cx.subscribe(&search_input, |view, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                view.set_search_query(query, cx);
            }
        }));
        subscriptions.push(cx.subscribe(&repo_diff_state, |view, _state, event: &DiffEvent, cx| {
            view.handle_repo_diff_event(event, cx);
        }));
        subscriptions.push(cx.observe(&repo_diff_state, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&scratch_diff_state, |_, _, cx| cx.notify()));

        let first_session = ScratchSession::new(
            1,
            t!("compare.session_title", n = 1).to_string(),
            t!("compare.left_pane").to_string(),
            t!("compare.right_pane").to_string(),
        );

        let mut view = Self {
            app,
            focus_handle,
            is_native_window,
            mode: initial_mode,
            follow: true,
            drawer_open: false,
            repo_snapshot: None,
            repo_diff_state,
            repo_active_hunk_index: 0,
            repo_json_format: false,
            repo_json_sort_keys: false,
            repo_json_error_before: None,
            repo_json_error_after: None,
            repo_rendered_patch: Arc::new(String::new()),
            repo_diff_mode: initial_diff_mode,
            repo_full_context: initial_full_context,
            repo_last_content_key: None,
            sessions: vec![first_session],
            active_session: 0,
            next_session_id: 2,
            scratch_diff_state,
            left_editor,
            right_editor,
            syncing_editors: false,
            compute_task_gen: 0,
            search_open: false,
            search_input,
            search_state: ui::DiffSearchState::default(),
            _subscriptions: subscriptions,
        };
        if let Some(snapshot) = initial_snapshot {
            view.apply_repo_snapshot(snapshot, false, cx);
        }
        view
    }

    pub fn active_session(&self) -> &ScratchSession {
        &self.sessions[self.active_session.min(self.sessions.len().saturating_sub(1))]
    }

    pub fn active_session_mut(&mut self) -> &mut ScratchSession {
        let idx = self.active_session.min(self.sessions.len().saturating_sub(1));
        &mut self.sessions[idx]
    }

    pub fn set_mode(&mut self, mode: DetachedDiffMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.search_open = false;
        self.search_state.left.open = false;
        self.search_state.right.open = false;
        let app = self.app.clone();
        cx.defer(move |cx| {
            app.update(cx, |app, cx| app.set_detached_diff_mode_state(mode, cx))
                .ok();
        });
        if mode == DetachedDiffMode::Scratch {
            self.sync_editors_from_active_session(window, cx);
        }
        cx.notify();
    }

    pub fn detach_repo_binding(&mut self, cx: &mut Context<Self>) {
        self.repo_snapshot = None;
        self.repo_last_content_key = None;
        self.repo_active_hunk_index = 0;
        self.repo_rendered_patch = Arc::new(String::new());
        self.repo_json_error_before = None;
        self.repo_json_error_after = None;
        let mode = self.repo_diff_mode;
        self.repo_diff_state.update(cx, |state, cx| {
            state.replace_files_with_options(Vec::new(), mode, None, Some(3), false, cx);
        });
        if self.mode == DetachedDiffMode::Repository {
            self.mode = DetachedDiffMode::Scratch;
        }
        cx.notify();
    }

    pub fn apply_repo_snapshot(
        &mut self,
        snapshot: DetachedRepoSnapshot,
        preserve_scroll: bool,
        cx: &mut Context<Self>,
    ) {
        let path_changed = self
            .repo_snapshot
            .as_ref()
            .and_then(|s| s.path.as_ref())
            != snapshot.path.as_ref();
        if path_changed {
            self.repo_active_hunk_index = 0;
            if !snapshot.is_json_candidate() {
                self.repo_json_format = false;
                self.repo_json_sort_keys = false;
            }
        }
        self.repo_snapshot = Some(snapshot);
        self.refresh_repo_diff_state(preserve_scroll && !path_changed, cx);
        cx.notify();
    }

    pub fn refresh_repo_diff_state(&mut self, preserve_scroll: bool, cx: &mut Context<Self>) {
        let Some(snapshot) = self.repo_snapshot.as_ref() else {
            return;
        };
        let raw_patch = snapshot.preferred_patch();
        let mut hasher = DefaultHasher::new();
        raw_patch.hash(&mut hasher);
        let patch_hash = hasher.finish();
        let content_key = (
            snapshot.tab_id,
            snapshot.path.clone(),
            patch_hash,
            self.repo_json_format,
            self.repo_json_sort_keys,
        );
        if self.repo_last_content_key.as_ref() == Some(&content_key) {
            return;
        }
        self.repo_last_content_key = Some(content_key);

        let filename = snapshot
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "file.txt".to_owned());

        let (effective_patch, err_before, err_after) =
            if (self.repo_json_format || self.repo_json_sort_keys) && !raw_patch.is_empty() {
                let opts = CompareTransformOptions {
                    format_json: true,
                    sort_json_keys: self.repo_json_sort_keys,
                    ignore_whitespace: false,
                };
                match transform_full_patch(Path::new(&filename), raw_patch, opts) {
                    Ok(Some(res)) => {
                        let patch = res.file_diff.patch.as_ref().clone();
                        let identical = res.file_diff.added == 0
                            && res.file_diff.removed == 0
                            && !patch.contains("@@");
                        if patch.is_empty() && raw_patch.contains("@@") && !identical {
                            (raw_patch.to_owned(), res.left_json_error, res.right_json_error)
                        } else {
                            (patch, res.left_json_error, res.right_json_error)
                        }
                    }
                    _ => (raw_patch.to_owned(), None, None),
                }
            } else {
                (raw_patch.to_owned(), None, None)
            };

        self.repo_json_error_before = err_before;
        self.repo_json_error_after = err_after;
        self.repo_rendered_patch = Arc::new(effective_patch.clone());

        let files = parse_unified_patch(&effective_patch);
        let mode = self.repo_diff_mode;
        let expand_all = self.repo_full_context;
        let ctx_lines = if expand_all { None } else { Some(3) };
        let inline_unit = Some(githunk_diff::DiffInlineUnit::Word);
        self.repo_diff_state.update(cx, |state, cx| {
            let keep_scroll = preserve_scroll && !state.files().is_empty();
            if keep_scroll {
                state.replace_files_preserving_scroll_with_options(
                    files,
                    mode,
                    inline_unit,
                    ctx_lines,
                    expand_all,
                    cx,
                );
            } else {
                state.replace_files_with_options(
                    files,
                    mode,
                    inline_unit,
                    ctx_lines,
                    expand_all,
                    cx,
                );
            }
            state.clear_syntax_highlighter(cx);
        });
    }

    pub fn toggle_follow(&mut self, cx: &mut Context<Self>) {
        self.follow = !self.follow;
        let follow = self.follow;
        let app = self.app.clone();
        cx.defer(move |cx| {
            app.update(cx, |app, cx| app.set_detached_diff_follow_state(follow, cx))
                .ok();
        });
        cx.notify();
    }

    pub fn toggle_drawer(&mut self, cx: &mut Context<Self>) {
        self.drawer_open = !self.drawer_open;
        cx.notify();
    }

    pub fn toggle_repo_json_format(&mut self, cx: &mut Context<Self>) {
        self.repo_json_format = !self.repo_json_format;
        if !self.repo_json_format {
            self.repo_json_sort_keys = false;
        }
        self.repo_last_content_key = None;
        self.refresh_repo_diff_state(true, cx);
        cx.notify();
    }

    pub fn toggle_repo_json_sort_keys(&mut self, cx: &mut Context<Self>) {
        self.repo_json_sort_keys = !self.repo_json_sort_keys;
        if self.repo_json_sort_keys {
            self.repo_json_format = true;
        }
        self.repo_last_content_key = None;
        self.refresh_repo_diff_state(true, cx);
        cx.notify();
    }

    pub fn set_diff_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        if self.repo_diff_mode == mode {
            return;
        }
        self.repo_diff_mode = mode;
        self.repo_diff_state.update(cx, |s, cx| s.set_mode(mode, cx));
        self.scratch_diff_state
            .update(cx, |s, cx| s.set_mode(mode, cx));
        let app = self.app.clone();
        cx.defer(move |cx| {
            app.update(cx, |app, cx| app.detached_diff_set_mode(mode, cx))
                .ok();
        });
        cx.notify();
    }

    pub fn toggle_full_context(&mut self, cx: &mut Context<Self>) {
        self.repo_full_context = !self.repo_full_context;
        self.repo_last_content_key = None;
        self.refresh_repo_diff_state(true, cx);
        self.schedule_scratch_recompute(true, cx);
        let app = self.app.clone();
        cx.defer(move |cx| {
            app.update(cx, |app, cx| app.detached_diff_toggle_full_context(cx))
                .ok();
        });
        cx.notify();
    }

    pub fn close_self_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = self.app.clone();
        if self.is_native_window {
            cx.defer(move |cx| {
                app.update(cx, |app, cx| app.handle_detached_window_closed(cx))
                    .ok();
            });
            window.remove_window();
        } else {
            cx.defer(move |cx| {
                app.update(cx, |app, cx| {
                    if let Some(idx) = app.app_tab_index(
                        crate::shell::AppTabId::Plugin(COMPARE_TAB_PLUGIN_ID),
                    ) {
                        app.close_tab(idx, cx);
                    }
                    app.handle_detached_window_closed(cx);
                })
                .ok();
            });
        }
    }

    fn handle_repo_diff_event(&mut self, event: &DiffEvent, cx: &mut Context<Self>) {
        if matches!(event, DiffEvent::SelectionChanged(_)) {
            cx.notify();
        }
    }


    fn render_top_mode_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let is_repo = self.mode == DetachedDiffMode::Repository;
        let is_scratch = self.mode == DetachedDiffMode::Scratch;
        let repo_label = self
            .repo_snapshot
            .as_ref()
            .map(|s| format!("{} · {}", t!("compare.mode_repo"), s.repo_name))
            .unwrap_or_else(|| t!("compare.mode_repo").to_string());

        div()
            .id("detached-diff-mode-bar")
            .h_9()
            .px_3()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .bg(colors.title_bar)
            .border_b_1()
            .border_color(colors.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("detached-mode-repo")
                            .icon(Icon::new(AssetIconName::GitCompare))
                            .label(repo_label)
                            .xsmall()
                            .when(is_repo, |b| b.secondary().toggled(true))
                            .when(!is_repo, |b| b.ghost())
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.set_mode(DetachedDiffMode::Repository, window, cx);
                            })),
                    )
                    .child(
                        Button::new("detached-mode-scratch")
                            .icon(Icon::new(AssetIconName::Columns2))
                            .label(t!("compare.mode_scratch").to_string())
                            .xsmall()
                            .when(is_scratch, |b| b.secondary().toggled(true))
                            .when(!is_scratch, |b| b.ghost())
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.set_mode(DetachedDiffMode::Scratch, window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(is_repo, |el| {
                        let dock_label = t!("diff.dock_back").to_string();
                        el.child(
                            Button::new("detached-dock-back")
                                .icon(Icon::new(AssetIconName::Minimize2))
                                .label(dock_label.clone())
                                .ghost()
                                .xsmall()
                                .tooltip(dock_label.clone())
                                .accessibility_label(dock_label)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    let app = view.app.clone();
                                    cx.defer(move |cx| {
                                        app.update(cx, |app, cx| app.dock_back_detached_diff(cx))
                                            .ok();
                                    });
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Render for DetachedDiffWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_native_window {
            let win_title = match self.mode {
                DetachedDiffMode::Repository => self
                    .repo_snapshot
                    .as_ref()
                    .and_then(|s| s.path.as_ref())
                    .map(|p| format!("{} — {}", p.display(), t!("compare.window_title_diff")))
                    .unwrap_or_else(|| t!("compare.window_title_diff").to_string()),
                DetachedDiffMode::Scratch => {
                    format!(
                        "{} — {}",
                        self.active_session().title,
                        t!("compare.window_title")
                    )
                }
            };
            window.set_window_title(&win_title);
        }

        let colors = cx.theme().colors;
        let body = match self.mode {
            DetachedDiffMode::Repository => self.render_repo_mode(window, cx),
            DetachedDiffMode::Scratch => self.render_scratch_mode(window, cx),
        };

        div()
            .id("detached-diff-window-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .text_color(colors.foreground)
            .track_focus(&self.focus_handle)
            .key_context("DetachedDiffWindow")
            .capture_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.to_ascii_lowercase();
                let cmd = event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
                let no_alt = !event.keystroke.modifiers.alt;
                if cmd && no_alt && !event.keystroke.modifiers.shift {
                    match key.as_str() {
                        // Cmd/Ctrl+W closes ONLY this detached window, never the main window.
                        "w" => {
                            view.close_self_window(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        "f" => {
                            if view.active_diff_state_entity().is_some() {
                                view.toggle_search(window, cx);
                                cx.stop_propagation();
                                return;
                            }
                        }
                        "enter" | "e" => {
                            if view.mode == DetachedDiffMode::Scratch {
                                view.toggle_scratch_view_state(window, cx);
                                cx.stop_propagation();
                                return;
                            }
                        }
                        _ => {}
                    }
                }
                if key == "escape" && view.search_open {
                    view.close_search(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(self.render_top_mode_bar(cx))
            .child(div().flex_1().min_h_0().min_w_0().flex().flex_col().child(body))
    }
}

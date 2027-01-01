use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_core::{
    ChangeKind, CompareTransformOptions, FileDiff, JsonErrorLocation, transform_full_patch,
};
use githunk_diff::{
    DiffDocumentFile as DiffFile, DiffLinePosition, DiffMode, NativeDiffEvent as DiffEvent,
    NativeDiffState as DiffState, parse_unified_patch,
};
use githunk_file_tree::{FileTreeView, normalize_tree_path_id};
use githunk_ui::settings::DiffInlineMode;
use githunk_ui::state::repo_tab::ActiveDiff;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tree::TreeState;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::shell::AppShell;

use super::local_search::LocalDiffSearch;
use super::model::{
    DetachedRepoContext, DetachedRepoFileEntry, DetachedRepoFileKind, DetachedRepoSnapshot,
};

pub struct DetachedRepoDiffWindowView {
    pub(super) window_id: u64,
    pub(super) app: WeakEntity<AppShell>,
    pub(super) focus_handle: FocusHandle,
    pub(super) is_native_window: bool,

    // Collapsible left File Tree state (default expanded)
    pub(super) tree_open: bool,
    pub(super) tree_view: FileTreeView,
    pub(super) expanded_tree_items: HashSet<SharedString>,
    pub(super) tree_state: Entity<TreeState>,

    // Isolated repository diff snapshot & viewer state
    pub(super) snapshot: DetachedRepoSnapshot,
    pub(super) diff_state: Entity<DiffState>,
    pub(super) active_hunk_index: usize,
    pub(super) diff_mode: DiffMode,
    pub(super) full_context: bool,
    pub(super) inline_mode: DiffInlineMode,
    pub(super) split_ratio: f32,

    // Multi-file diff view state (isolated to this detached window)
    pub(super) multi_file: bool,
    pub(super) multi_file_loading: Option<(usize, usize)>,
    pub(super) multi_file_gen: u64,
    pub(super) multi_file_pending_scroll: Option<String>,
    pub(super) multi_file_patch: Arc<String>,
    pub(super) multi_file_added: u32,
    pub(super) multi_file_removed: u32,

    // Non-destructive JSON view transforms (single-file mode)
    pub(super) json_format: bool,
    pub(super) json_sort_keys: bool,
    pub(super) json_error_before: Option<JsonErrorLocation>,
    pub(super) json_error_after: Option<JsonErrorLocation>,
    pub(super) rendered_patch: Arc<String>,
    pub(super) last_content_key: Option<(Option<PathBuf>, u64, bool, bool, bool)>,

    // Pointer hover & isolated Cmd+F search
    pub(super) hovered_line: Option<DiffLinePosition>,
    pub(super) search: LocalDiffSearch,

    _subscriptions: Vec<Subscription>,
}

impl DetachedRepoDiffWindowView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        window_id: u64,
        app: WeakEntity<AppShell>,
        initial_snapshot: DetachedRepoSnapshot,
        initial_diff_mode: DiffMode,
        initial_full_context: bool,
        initial_inline_mode: DiffInlineMode,
        initial_split_ratio: f32,
        initial_multi_file: bool,
        is_native_window: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let diff_state =
            cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(initial_diff_mode));
        let tree_state = cx.new(|cx| TreeState::new(cx));
        let search = LocalDiffSearch::new(window, cx);

        let mut subscriptions = Vec::new();
        subscriptions.push(search.subscribe(
            cx,
            |view, query, cx| {
                let patch = view.active_search_patch();
                view.search.set_query(query, &view.diff_state, &patch, cx);
                cx.notify();
            },
            |view, cx| {
                view.search.step(true, &view.diff_state, cx);
                cx.notify();
            },
        ));
        subscriptions.push(cx.subscribe(&diff_state, |view, _state, event: &DiffEvent, cx| {
            if matches!(event, DiffEvent::SelectionChanged(_)) {
                cx.notify();
            }
            let _ = view;
        }));
        subscriptions.push(cx.observe(&diff_state, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&tree_state, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe_window_activation(window, {
            let app_for_activation = app.clone();
            move |_view, window, cx| {
                let active = window.is_window_active();
                app_for_activation
                    .update(cx, |app, _| {
                        if active {
                            app.set_active_detached_diff_host_window(Some(window_id));
                        } else {
                            app.clear_active_detached_diff_host_window_if(window_id);
                        }
                    })
                    .ok();
            }
        }));
        if window.is_window_active() {
            app.update(cx, |app, _| {
                app.set_active_detached_diff_host_window(Some(window_id));
            })
            .ok();
        }

        let mut view = Self {
            window_id,
            app,
            focus_handle,
            is_native_window,
            tree_open: true,
            tree_view: FileTreeView::Tree,
            expanded_tree_items: HashSet::new(),
            tree_state,
            snapshot: initial_snapshot,
            diff_state,
            active_hunk_index: 0,
            diff_mode: initial_diff_mode,
            full_context: initial_full_context,
            inline_mode: initial_inline_mode,
            split_ratio: initial_split_ratio,
            multi_file: false,
            multi_file_loading: None,
            multi_file_gen: 0,
            multi_file_pending_scroll: None,
            multi_file_patch: Arc::new(String::new()),
            multi_file_added: 0,
            multi_file_removed: 0,
            json_format: false,
            json_sort_keys: false,
            json_error_before: None,
            json_error_after: None,
            rendered_patch: Arc::new(String::new()),
            last_content_key: None,
            hovered_line: None,
            search,
            _subscriptions: subscriptions,
        };
        view.expand_all_tree_items_initial();
        view.sync_tree_state(cx);
        view.refresh_diff_state(false, cx);
        if initial_multi_file && view.can_toggle_multi_file() {
            view.multi_file = true;
            view.multi_file_gen = view.multi_file_gen.wrapping_add(1);
            let total = view.multi_file_scope_count();
            view.multi_file_loading = Some((0, total));
            view.multi_file_pending_scroll = view
                .snapshot
                .path
                .as_deref()
                .map(normalize_tree_path_id);
        }
        view
    }

    pub fn window_id(&self) -> u64 {
        self.window_id
    }

    pub fn snapshot(&self) -> &DetachedRepoSnapshot {
        &self.snapshot
    }

    pub fn diff_state_entity(&self) -> Entity<DiffState> {
        self.diff_state.clone()
    }



    /// Applies an independently loaded single-file diff for a file selected
    /// inside this detached window without affecting the main window's `RepoTab`.
    pub fn apply_loaded_file_diff(
        &mut self,
        entry: &DetachedRepoFileEntry,
        target: ActiveDiff,
        result: Result<(FileDiff, Vec<DiffFile>), String>,
        cx: &mut Context<Self>,
    ) {
        self.snapshot.target = Some(target);
        self.snapshot.path = Some(entry.path.clone());
        self.snapshot.is_working_tree = matches!(
            entry.kind,
            DetachedRepoFileKind::WorkingTreeUnstaged | DetachedRepoFileKind::WorkingTreeStaged
        );
        self.snapshot.has_change = self.snapshot.is_working_tree;
        self.snapshot.change_is_staged = entry.kind == DetachedRepoFileKind::WorkingTreeStaged;
        self.update_selected_file_markers(&entry.path, entry.kind);
        if !self.snapshot.is_json_candidate() {
            self.json_format = false;
            self.json_sort_keys = false;
        }
        self.active_hunk_index = 0;
        self.snapshot.loading = false;

        match result {
            Ok((diff, _parsed_files)) => {
                self.snapshot.old_path = diff.old_path;
                self.snapshot.added = diff.added;
                self.snapshot.removed = diff.removed;
                self.snapshot.patch = diff.patch;
                self.snapshot.full_patch = diff.full_patch;
                self.snapshot.error = None;
            }
            Err(err) => {
                self.snapshot.error = Some(err);
                self.snapshot.added = 0;
                self.snapshot.removed = 0;
                self.snapshot.patch = Arc::new(String::new());
                self.snapshot.full_patch = Arc::new(String::new());
            }
        }
        self.last_content_key = None;
        self.sync_tree_state(cx);
        if !self.multi_file_active() {
            self.refresh_diff_state(false, cx);
        }
        cx.notify();
    }

    fn update_selected_file_markers(&mut self, path: &Path, kind: DetachedRepoFileKind) {
        self.snapshot.active_file_index = None;
        for (ix, item) in self.snapshot.files.iter_mut().enumerate() {
            let selected = item.path == path && item.kind == kind;
            item.is_selected = selected;
            if selected {
                self.snapshot.active_file_index = Some(ix);
            }
        }
    }

    pub(super) fn active_file_entry(&self) -> Option<DetachedRepoFileEntry> {
        self.snapshot
            .active_file_index
            .and_then(|idx| self.snapshot.files.get(idx))
            .or_else(|| self.snapshot.files.iter().find(|f| f.is_selected))
            .cloned()
    }

    pub fn set_loading_file(&mut self, entry: &DetachedRepoFileEntry, cx: &mut Context<Self>) {
        self.snapshot.path = Some(entry.path.clone());
        self.snapshot.loading = true;
        self.snapshot.error = None;
        self.update_selected_file_markers(&entry.path, entry.kind);
        self.sync_tree_state(cx);
        cx.notify();
    }

    pub fn select_working_tree_file(
        &mut self,
        path: PathBuf,
        staged: bool,
        cx: &mut Context<Self>,
    ) {
        let kind = if staged {
            DetachedRepoFileKind::WorkingTreeStaged
        } else {
            DetachedRepoFileKind::WorkingTreeUnstaged
        };
        let entry = self
            .snapshot
            .files
            .iter()
            .find(|f| f.path == path && f.kind == kind)
            .cloned()
            .unwrap_or_else(|| DetachedRepoFileEntry {
                path: path.clone(),
                old_path: None,
                kind,
                status: ChangeKind::Modified,
                is_selected: true,
            });
        let section_changed = staged != self.snapshot.change_is_staged;
        self.snapshot.path = Some(path.clone());
        self.snapshot.change_is_staged = staged;
        self.snapshot.is_working_tree = true;
        self.snapshot.has_change = true;
        self.update_selected_file_markers(&path, kind);
        self.sync_tree_state(cx);

        if self.multi_file {
            if section_changed {
                if self.can_toggle_multi_file() {
                    self.start_multi_file_load(cx);
                } else {
                    self.select_file_entry(entry, cx);
                }
            } else if self.can_toggle_multi_file() {
                let norm = normalize_tree_path_id(&path);
                if !self.diff_state.update(cx, |s, cx| s.scroll_to_file(&norm, cx)) {
                    self.multi_file_pending_scroll = Some(norm);
                    if self.multi_file_loading.is_none() {
                        self.start_multi_file_load(cx);
                    }
                }
            } else {
                self.select_file_entry(entry, cx);
            }
            cx.notify();
            return;
        }
        self.select_file_entry(entry, cx);
    }

    pub fn select_commit_or_comparison_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let kind = match self.snapshot.context {
            DetachedRepoContext::Comparison { .. } => DetachedRepoFileKind::Comparison,
            _ => DetachedRepoFileKind::Commit,
        };
        let entry = self
            .snapshot
            .files
            .iter()
            .find(|f| f.path == path)
            .cloned()
            .unwrap_or_else(|| DetachedRepoFileEntry {
                path: path.clone(),
                old_path: None,
                kind,
                status: ChangeKind::Modified,
                is_selected: true,
            });
        self.snapshot.path = Some(path.clone());
        self.update_selected_file_markers(&path, entry.kind);
        self.sync_tree_state(cx);

        if self.multi_file_active() {
            let norm = normalize_tree_path_id(&path);
            if !self.diff_state.update(cx, |s, cx| s.scroll_to_file(&norm, cx)) {
                self.multi_file_pending_scroll = Some(norm);
                if self.multi_file_loading.is_none() {
                    self.start_multi_file_load(cx);
                }
            }
            cx.notify();
            return;
        }
        self.select_file_entry(entry, cx);
    }

    pub fn refresh_diff_state(&mut self, preserve_scroll: bool, cx: &mut Context<Self>) {
        if self.multi_file_active() {
            let mode = self.diff_mode;
            let expand_all = self.full_context;
            let ctx_lines = if expand_all { None } else { Some(3) };
            let inline_unit = self.inline_mode.to_inline_unit();
            self.diff_state.update(cx, |state, cx| {
                let files = state.files().to_vec();
                state.replace_files_preserving_scroll_with_options(
                    files,
                    mode,
                    inline_unit,
                    ctx_lines,
                    expand_all,
                    cx,
                );
            });
            return;
        }

        let raw_patch = self.snapshot.preferred_patch();
        let mut hasher = DefaultHasher::new();
        raw_patch.hash(&mut hasher);
        let patch_hash = hasher.finish();
        let content_key = (
            self.snapshot.path.clone(),
            patch_hash,
            self.json_format,
            self.json_sort_keys,
            self.full_context,
        );
        if self.last_content_key.as_ref() == Some(&content_key) {
            return;
        }
        self.last_content_key = Some(content_key);

        let filename = self
            .snapshot
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "file.txt".to_owned());

        let (effective_patch, err_before, err_after) =
            if (self.json_format || self.json_sort_keys) && !raw_patch.is_empty() {
                let opts = CompareTransformOptions {
                    format_json: true,
                    sort_json_keys: self.json_sort_keys,
                    ignore_whitespace: false,
                };
                match transform_full_patch(Path::new(&filename), raw_patch, opts) {
                    Ok(Some(res)) => {
                        let patch = res.file_diff.patch.as_ref().clone();
                        let identical = res.file_diff.added == 0
                            && res.file_diff.removed == 0
                            && !patch.contains("@@");
                        if patch.is_empty() && raw_patch.contains("@@") && !identical {
                            (
                                raw_patch.to_owned(),
                                res.left_json_error,
                                res.right_json_error,
                            )
                        } else {
                            (patch, res.left_json_error, res.right_json_error)
                        }
                    }
                    _ => (raw_patch.to_owned(), None, None),
                }
            } else {
                (raw_patch.to_owned(), None, None)
            };

        self.json_error_before = err_before;
        self.json_error_after = err_after;
        self.rendered_patch = Arc::new(effective_patch.clone());

        let files = parse_unified_patch(&effective_patch);
        let mode = self.diff_mode;
        let expand_all = self.full_context;
        let ctx_lines = if expand_all { None } else { Some(3) };
        let inline_unit = self.inline_mode.to_inline_unit();
        self.diff_state.update(cx, |state, cx| {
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
        if self.search.open {
            let patch = self.active_search_patch();
            self.search.recompute(&self.diff_state, &patch, cx);
        }
    }

    pub fn toggle_tree_panel(&mut self, cx: &mut Context<Self>) {
        self.tree_open = !self.tree_open;
        cx.notify();
    }

    pub fn toggle_json_format(&mut self, cx: &mut Context<Self>) {
        self.json_format = !self.json_format;
        if !self.json_format {
            self.json_sort_keys = false;
        }
        self.last_content_key = None;
        self.refresh_diff_state(true, cx);
        cx.notify();
    }

    pub fn toggle_json_sort_keys(&mut self, cx: &mut Context<Self>) {
        self.json_sort_keys = !self.json_sort_keys;
        if self.json_sort_keys {
            self.json_format = true;
        }
        self.last_content_key = None;
        self.refresh_diff_state(true, cx);
        cx.notify();
    }

    pub fn set_diff_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        if self.diff_mode == mode {
            return;
        }
        self.diff_mode = mode;
        self.diff_state.update(cx, |s, cx| s.set_mode(mode, cx));
        cx.notify();
    }

    pub fn toggle_full_context(&mut self, cx: &mut Context<Self>) {
        self.full_context = !self.full_context;
        self.last_content_key = None;
        self.refresh_diff_state(true, cx);
        cx.notify();
    }

    pub fn set_inline_mode(&mut self, inline_mode: DiffInlineMode, cx: &mut Context<Self>) {
        if self.inline_mode == inline_mode {
            return;
        }
        self.inline_mode = inline_mode;
        self.last_content_key = None;
        self.refresh_diff_state(true, cx);
        cx.notify();
    }

    pub fn set_split_ratio(&mut self, ratio: f32, cx: &mut Context<Self>) {
        self.split_ratio = ratio.clamp(0.2, 0.8);
        cx.notify();
    }

    pub fn step_file(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.snapshot.files.is_empty() {
            return;
        }
        let len = self.snapshot.files.len() as isize;
        let current = self.snapshot.active_file_index.unwrap_or(0) as isize;
        let next = (current + delta).rem_euclid(len) as usize;
        if let Some(entry) = self.snapshot.files.get(next).cloned() {
            match entry.kind {
                DetachedRepoFileKind::WorkingTreeUnstaged => {
                    self.select_working_tree_file(entry.path, false, cx);
                }
                DetachedRepoFileKind::WorkingTreeStaged => {
                    self.select_working_tree_file(entry.path, true, cx);
                }
                DetachedRepoFileKind::Commit | DetachedRepoFileKind::Comparison => {
                    self.select_commit_or_comparison_file(entry.path, cx);
                }
            }
        }
    }

    pub fn select_file_entry(&mut self, entry: DetachedRepoFileEntry, cx: &mut Context<Self>) {
        self.set_loading_file(&entry, cx);
        let app = self.app.clone();
        let window_id = self.window_id;
        cx.defer(move |cx| {
            app.update(cx, |app, cx| {
                app.load_detached_repo_window_diff(window_id, entry, cx);
            })
            .ok();
        });
    }

    pub fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let patch = self.active_search_patch();
        self.search
            .toggle(&self.diff_state, &patch, &self.focus_handle, window, cx);
        cx.notify();
    }

    pub fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.close(&self.focus_handle, window, cx);
        cx.notify();
    }

    pub fn close_self_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = self.app.clone();
        let window_id = self.window_id;
        cx.defer(move |cx| {
            app.update(cx, |app, cx| app.handle_repo_window_closed(window_id, cx))
                .ok();
        });
        if self.is_native_window {
            window.remove_window();
        }
    }

    fn render_titlebar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let file_count = self.snapshot.files.len();
        let active_idx = self.snapshot.active_file_index.map(|i| i + 1).unwrap_or(0);
        let can_step = file_count > 1;
        let repo_name = self.snapshot.repo_name.clone();
        let context_badge = self.snapshot.context_badge();

        let toggle_tree_label = t!("diff.toggle_files_drawer").to_string();
        let prev_file_label = t!("diff.prev_file").to_string();
        let next_file_label = t!("diff.next_file").to_string();
        let dock_label = t!("diff.dock_back").to_string();

        let leading_inset = if self.is_native_window {
            githunk_ui::ui::titlebar::effective_titlebar_leading_inset(
                cfg!(target_os = "macos"),
                window.is_fullscreen(),
            )
        } else {
            None
        };

        let left = div()
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .child(
                Button::new("detached-repo-toggle-tree")
                    .icon(Icon::new(AssetIconName::PanelLeft))
                    .xsmall()
                    .when(self.tree_open, |b| b.secondary().toggled(true))
                    .when(!self.tree_open, |b| b.ghost())
                    .tooltip(toggle_tree_label.clone())
                    .accessibility_label(toggle_tree_label)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.toggle_tree_panel(cx);
                    })),
            )
            .child(
                Icon::new(AssetIconName::GitCompare)
                    .size_3p5()
                    .text_color(colors.muted_foreground),
            )
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.foreground)
                    .truncate()
                    .child(repo_name),
            )
            .child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(colors.muted.opacity(0.6))
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(context_badge),
            );

        let right = div()
            .flex()
            .items_center()
            .gap_1p5()
            .flex_shrink_0()
            .when(file_count > 0, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .child(
                            Button::new("detached-repo-prev-file")
                                .icon(Icon::new(AssetIconName::ChevronUp))
                                .ghost()
                                .xsmall()
                                .disabled(!can_step)
                                .tooltip(prev_file_label.clone())
                                .accessibility_label(prev_file_label)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.step_file(-1, cx);
                                })),
                        )
                        .child(
                            div()
                                .px_1()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(format!("{active_idx} / {file_count}")),
                        )
                        .child(
                            Button::new("detached-repo-next-file")
                                .icon(Icon::new(AssetIconName::ChevronDown))
                                .ghost()
                                .xsmall()
                                .disabled(!can_step)
                                .tooltip(next_file_label.clone())
                                .accessibility_label(next_file_label)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.step_file(1, cx);
                                })),
                        ),
                )
            })
            .child(div().w(px(1.0)).h_4().bg(colors.border))
            .child(
                Button::new("detached-repo-dock-back")
                    .icon(Icon::new(AssetIconName::Minimize2))
                    .label(dock_label.clone())
                    .ghost()
                    .xsmall()
                    .tooltip(dock_label.clone())
                    .accessibility_label(dock_label)
                    .on_click(cx.listener(|view, _, _, cx| {
                        let app = view.app.clone();
                        let window_id = view.window_id;
                        cx.defer(move |cx| {
                            app.update(cx, |app, cx| {
                                app.dock_back_detached_repo_window(window_id, cx);
                            })
                            .ok();
                        });
                    })),
            );

        TitleBar::new()
            .h_10()
            .when_some(leading_inset, |bar, inset| bar.pl(inset))
            .child(
                div()
                    .size_full()
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(left)
                    .child(right),
            )
            .into_any_element()
    }
}

impl Render for DetachedRepoDiffWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_native_window {
            let win_title = self
                .snapshot
                .path
                .as_ref()
                .map(|p| format!("{} — {}", p.display(), self.snapshot.repo_name))
                .unwrap_or_else(|| {
                    format!(
                        "{} — {}",
                        self.snapshot.repo_name,
                        t!("compare.window_title_diff")
                    )
                });
            window.set_window_title(&win_title);
        }

        let colors = cx.theme().colors;
        let titlebar = self.render_titlebar(window, cx);
        let tree_panel = self
            .tree_open
            .then(|| self.render_file_tree_panel(window, cx));
        let diff_pane = self.render_diff_pane(window, cx);

        div()
            .id(("detached-repo-diff-root", self.window_id))
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .text_color(colors.foreground)
            .track_focus(&self.focus_handle)
            .key_context("DetachedRepoDiffWindow")
            .capture_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.to_ascii_lowercase();
                let cmd = event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
                let alt = event.keystroke.modifiers.alt;
                let shift = event.keystroke.modifiers.shift;
                if cmd && !alt && !shift {
                    match key.as_str() {
                        "w" => {
                            view.close_self_window(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        "f" => {
                            view.toggle_search(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        _ => {}
                    }
                }
                if alt && !cmd && !shift {
                    match key.as_str() {
                        "up" => {
                            view.step_file(-1, cx);
                            cx.stop_propagation();
                            return;
                        }
                        "down" => {
                            view.step_file(1, cx);
                            cx.stop_propagation();
                            return;
                        }
                        _ => {}
                    }
                }
                if key == "escape" && view.search.open {
                    view.close_search(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(titlebar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .children(tree_panel)
                    .child(div().flex_1().min_w_0().min_h_0().flex().child(diff_pane)),
            )
    }
}

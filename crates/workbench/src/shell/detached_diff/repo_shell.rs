use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::FileBlame;
use githunk_diff::{DiffDocumentFile as DiffFile, DiffMode};
use githunk_plugin_api::ServiceKey;
use githunk_ui::settings::AppSettings;
use githunk_ui::state::repo_tab::{ActiveDiff, RepoTab};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::TitleBar;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::shell::{
    AppBootstrapPaths, AppShell, AppTab, BlameCacheEntry, CloseDiff, CloseDiffSearch,
    CodeCursorDown, CodeCursorUp, ConflictRedo, ConflictUndo, DiffNextHunk, DiffPrevHunk,
    DiffSelectNextMatch, EditorSearchTarget, FocusCommitSearch, NextDiffSearchMatch,
    PreviousDiffSearchMatch, SaveResolvedConflict, StartupConfig, ZoomIn, ZoomOut, ZoomReset,
    settings, ui,
};

pub(super) fn expand_ancestors_for_working_tree(
    expanded: &mut HashSet<SharedString>,
    path: &Path,
    staged: bool,
) {
    expanded.insert(if staged {
        SharedString::from("group:staged")
    } else {
        SharedString::from("group:unstaged")
    });
    let mut cur = path.parent();
    while let Some(dir) = cur {
        if dir.as_os_str().is_empty() {
            break;
        }
        expanded.insert(ui::selected_item_id_for_section(dir, staged, true));
        cur = dir.parent();
    }
}

pub(super) fn expand_ancestors_for_commit_tree(expanded: &mut HashSet<SharedString>, path: &Path) {
    let mut cur = path.parent();
    while let Some(dir) = cur {
        if dir.as_os_str().is_empty() {
            break;
        }
        expanded.insert(ui::selected_tree_item_id(dir, true));
        cur = dir.parent();
    }
}

/// Shared plugin service handles copied from the main window's `AppShell` so a
/// detached `AppShell` renders custom diff/preview renderers (Markdown, Image,
/// SVG), mailmap preferences, and author avatars without mounting duplicate
/// plugins.
pub struct SharedParentServices {
    pub diff_renderer_registry:
        Option<Rc<<githunk_plugin_api::DiffRendererRegistryServiceKey as ServiceKey>::Service>>,
    pub mailmap_preference:
        Option<Rc<<githunk_shell_services::MailmapPreferenceKey as ServiceKey>::Service>>,
    pub author_identity:
        Option<Rc<<githunk_plugin_api::AuthorIdentityServiceKey as ServiceKey>::Service>>,
}

use super::compare_select::{CompareSelectCache, CompareSelectSide};

/// Runtime metadata marking an [`AppShell`] instance as an isolated detached
/// Repository Diff window.
pub struct DetachedDiffHostContext {
    pub window_id: u64,
    pub source_tab_id: u64,
    pub repo_name: String,
    pub parent: WeakEntity<AppShell>,
    pub inspector_open: bool,
    pub is_native_window: bool,
    pub open_select: Option<CompareSelectSide>,
    pub select_highlight: usize,
    pub select_scroll: UniformListScrollHandle,
    pub(crate) select_cache: Option<CompareSelectCache>,
    pub picker_search_input: Entity<gpui_kit::component::input::InputState>,
    pub _picker_search_subscription: Subscription,
    pub pending_preferred_path: Option<PathBuf>,
}

/// Snapshot of state captured from the main [`AppShell`] at pop-out time so the
/// detached [`AppShell`] starts fully populated and completely isolated.
pub struct DetachedDiffInit {
    pub window_id: u64,
    pub source_tab_id: u64,
    pub repo_name: String,
    pub parent: WeakEntity<AppShell>,
    pub tab_snapshot: RepoTab,
    pub initial_diff_files: Option<Vec<DiffFile>>,
    pub settings: AppSettings,
    pub keymap: githunk_ui::keymap::KeymapStore,
    pub workspaces: githunk_core::workspace::WorkspaceStore,
    pub services: githunk_backend::AppServices,
    pub host: Arc<dyn githunk_platform::AppHost>,
    pub diff_mode: DiffMode,
    pub diff_split_ratio: f32,
    pub diff_full_context: bool,
    pub diff_inline_mode: settings::DiffInlineMode,
    pub diff_multi_file: bool,
    pub diff_markdown_preview: bool,
    pub file_tree_view: ui::FileTreeView,
    pub commit_file_tree_view: ui::FileTreeView,
    pub expanded_tree_items: HashSet<SharedString>,
    pub shared_services: SharedParentServices,
    pub is_native_window: bool,
}

impl AppShell {
    /// Constructs a lightweight, isolated [`AppShell`] configured for a
    /// detached Repository Diff window, reusing 100% of the main window's
    /// Diff, Blame, File History, Custom Renderer, Conflict, Multi-File,
    /// Commit Detail, Changed Files, Review Verdict, Context Menu, and Search
    /// stack.
    pub fn new_detached_diff(
        init: DetachedDiffInit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let picker_search_input = cx.new(|cx| {
            gpui_kit::component::input::InputState::new(window, cx)
                .placeholder(t!("diff.switcher_search_placeholder").to_string())
        });
        let picker_search_subscription = cx.subscribe(
            &picker_search_input,
            |_app, _input, event: &gpui_kit::component::input::InputEvent, cx| {
                if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        let host_ctx = DetachedDiffHostContext {
            window_id: init.window_id,
            source_tab_id: init.source_tab_id,
            repo_name: init.repo_name,
            parent: init.parent,
            inspector_open: true,
            is_native_window: init.is_native_window,
            open_select: None,
            select_highlight: 0,
            select_scroll: UniformListScrollHandle::new(),
            select_cache: None,
            picker_search_input,
            _picker_search_subscription: picker_search_subscription,
            pending_preferred_path: None,
        };
        let mut app = Self::build_shell_core(
            StartupConfig {
                settings: init.settings,
                workspaces: init.workspaces,
                keymap: init.keymap,
            },
            AppBootstrapPaths {
                settings_path: None,
                keymap_path: None,
                workspaces_path: None,
            },
            init.services,
            init.host,
            githunk_ui::ShellPlatformCallbacks::default(),
            Some(host_ctx),
            window,
            cx,
        );

        if let Some(svc) = init.shared_services.diff_renderer_registry {
            app.plugins
                .services()
                .provide_protected::<githunk_plugin_api::DiffRendererRegistryServiceKey>(svc);
        }
        if let Some(svc) = init.shared_services.mailmap_preference {
            app.plugins
                .services()
                .provide_protected::<githunk_shell_services::MailmapPreferenceKey>(svc);
        }
        if let Some(svc) = init.shared_services.author_identity {
            app.plugins
                .services()
                .provide_protected::<githunk_plugin_api::AuthorIdentityServiceKey>(svc);
        }

        let tab_entity = cx.new(|_| init.tab_snapshot);
        app.tab_state
            .tabs
            .push(AppTab::repository(init.source_tab_id, tab_entity.clone()));
        app.tab_state.active_tab = Some(0);

        app.file_tree_diff.diff_mode = init.diff_mode;
        app.file_tree_diff.diff_split_ratio = init.diff_split_ratio;
        app.file_tree_diff.diff_full_context = init.diff_full_context;
        app.file_tree_diff.diff_inline_mode = init.diff_inline_mode;
        app.file_tree_diff.diff_multi_file = init.diff_multi_file;
        app.file_tree_diff.diff_markdown_preview = init.diff_markdown_preview;
        app.file_tree_diff.file_tree_view = init.file_tree_view;
        app.file_tree_diff.commit_file_tree_view = init.commit_file_tree_view;
        app.file_tree_diff.expanded_tree_items = init.expanded_tree_items;

        // Guarantee ancestor directories of the originally selected file are
        // expanded so `sync_file_tree` / `sync_commit_file_tree` immediately
        // reveal and highlight the active file on window open.
        let initial_target = tab_entity.read(cx).active_diff_target();
        let initial_staged = tab_entity.read(cx).selected_change_is_staged();
        match initial_target.as_ref() {
            Some(ActiveDiff::WorkingTree { path }) => {
                expand_ancestors_for_working_tree(
                    &mut app.file_tree_diff.expanded_tree_items,
                    path,
                    initial_staged,
                );
            }
            Some(ActiveDiff::Commit { path, .. } | ActiveDiff::Comparison { path, .. }) => {
                expand_ancestors_for_commit_tree(&mut app.file_tree_diff.expanded_tree_items, path);
            }
            None => {}
        }

        app.sync_file_tree(cx);
        app.sync_commit_file_tree(cx);

        if app.file_tree_diff.diff_multi_file {
            app.load_active_multi_file_diff(cx);
        } else if let (Some(target), Some(files)) = (initial_target, init.initial_diff_files) {
            let overview_patch = {
                let tab_ref = tab_entity.read(cx);
                let diff = match &target {
                    ActiveDiff::Comparison { .. } => tab_ref.comparison_diff(),
                    _ => tab_ref.diff(),
                };
                diff.map(|d| {
                    if !d.full_patch.is_empty() {
                        Arc::clone(&d.full_patch)
                    } else {
                        Arc::clone(&d.patch)
                    }
                })
                .unwrap_or_default()
            };
            let state = match &target {
                ActiveDiff::Comparison { comparison, path } => {
                    if let Some(diff) = tab_entity.read(cx).comparison_diff().cloned() {
                        let tab_ref = tab_entity.read(cx);
                        let key = (
                            tab_ref.id,
                            tab_ref.active_worktree.clone(),
                            path.clone(),
                            *comparison,
                        );
                        app.file_tree_diff.comparison_diffs.put(key, Arc::new(diff));
                    }
                    app.comparison_diff_state(&tab_entity, *comparison, path, cx)
                }
                _ => app.diff_state_for_target(&tab_entity, &target, cx),
            };
            app.apply_diff_state_preferences(&state, Some(files), overview_patch.as_str(), cx);
        } else {
            app.load_active_diff(tab_entity, cx);
        }
        app
    }

    pub(crate) fn active_loaded_blame_file(&self, cx: &App) -> Option<Arc<FileBlame>> {
        self.file_tree_diff
            .diff_blame_enabled
            .then(|| self.active_blame_key(cx))
            .flatten()
            .and_then(|key| match self.file_tree_diff.blame_cache.peek(&key) {
                Some(BlameCacheEntry::Loaded(file_blame)) => Some(Arc::clone(file_blame)),
                _ => None,
            })
    }

    pub fn toggle_detached_inspector(&mut self, cx: &mut Context<Self>) {
        if let Some(ctx) = self.detached_diff_host.as_mut() {
            ctx.inspector_open = !ctx.inspector_open;
            cx.notify();
        }
    }

    pub fn close_detached_diff_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ctx) = self.detached_diff_host.as_ref() {
            let window_id = ctx.window_id;
            let parent = ctx.parent.clone();
            let is_native = ctx.is_native_window;
            parent
                .update(cx, |parent, cx| {
                    parent.handle_repo_window_closed(window_id, cx);
                })
                .ok();
            if is_native {
                window.remove_window();
            }
        }
    }

    pub fn dock_back_self(&mut self, cx: &mut Context<Self>) {
        if let Some(ctx) = self.detached_diff_host.as_ref() {
            let window_id = ctx.window_id;
            let parent = ctx.parent.clone();
            cx.defer(move |cx| {
                parent
                    .update(cx, |parent, cx| {
                        parent.dock_back_detached_repo_window(window_id, cx);
                    })
                    .ok();
            });
        }
    }

    /// Returns `(entries, active_index)` for prev/next file navigation in the
    /// detached titlebar, where each entry is `(path, is_staged)`.
    pub fn detached_file_list(&self, cx: &App) -> (Vec<(PathBuf, bool)>, Option<usize>) {
        let Some(tab) = self.active_tab() else {
            return (Vec::new(), None);
        };
        let tab_ref = tab.read(cx);
        let target = tab_ref.active_diff_target();
        match target {
            Some(ActiveDiff::WorkingTree { path }) => {
                let selected_staged = tab_ref.selected_change_is_staged();
                let entries: Vec<(PathBuf, bool)> = tab_ref
                    .changes()
                    .iter()
                    .map(|c| (c.path.clone(), c.is_staged()))
                    .collect();
                let active_idx = entries
                    .iter()
                    .position(|(p, staged)| *p == path && *staged == selected_staged)
                    .or_else(|| entries.iter().position(|(p, _)| *p == path));
                (entries, active_idx)
            }
            Some(ActiveDiff::Commit { oid, path }) => {
                let entries: Vec<(PathBuf, bool)> = tab_ref
                    .commit_files(oid)
                    .map(|files| files.iter().map(|f| (f.path.clone(), false)).collect())
                    .unwrap_or_default();
                let active_idx = entries.iter().position(|(p, _)| *p == path);
                (entries, active_idx)
            }
            Some(ActiveDiff::Comparison { comparison, path }) => {
                let entries: Vec<(PathBuf, bool)> = tab_ref
                    .comparison_files(comparison)
                    .map(|files| files.iter().map(|f| (f.path.clone(), false)).collect())
                    .unwrap_or_default();
                let active_idx = entries.iter().position(|(p, _)| *p == path);
                (entries, active_idx)
            }
            None => (Vec::new(), None),
        }
    }

    pub fn step_detached_file(&mut self, delta: isize, cx: &mut Context<Self>) {
        let (entries, active_idx) = self.detached_file_list(cx);
        if entries.is_empty() {
            return;
        }
        let len = entries.len() as isize;
        let current = active_idx.map(|i| i as isize).unwrap_or(0);
        let next_idx = ((current + delta).rem_euclid(len)) as usize;
        let (next_path, next_staged) = entries[next_idx].clone();
        let target = self
            .active_tab()
            .and_then(|t| t.read(cx).active_diff_target());
        match target {
            Some(ActiveDiff::WorkingTree { .. }) => {
                self.select_path(next_path, next_staged, cx);
            }
            Some(ActiveDiff::Commit { .. }) => {
                self.select_commit_path(next_path, cx);
            }
            Some(ActiveDiff::Comparison { .. }) => {
                self.select_comparison_path(next_path, cx);
            }
            None => {}
        }
    }

    fn render_detached_titlebar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let Some(ctx) = self.detached_diff_host.as_ref() else {
            return div().into_any_element();
        };
        let repo_name = ctx.repo_name.clone();
        let inspector_open = ctx.inspector_open;
        let is_native = ctx.is_native_window;
        let (entries, active_idx) = self.detached_file_list(cx);
        let file_count = entries.len();
        let file_pos_label = active_idx
            .map(|i| format!("{}/{}", i + 1, file_count))
            .unwrap_or_else(|| format!("0/{}", file_count));

        let inspector_tooltip = if inspector_open {
            t!("inspector.collapse").to_string()
        } else {
            t!("inspector.expand").to_string()
        };

        let left = div()
            .flex()
            .items_center()
            .gap_2()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.foreground)
                    .truncate()
                    .child(repo_name),
            );

        let right = div()
            .flex()
            .items_center()
            .gap_1p5()
            .flex_shrink_0()
            .when(file_count > 1, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .child(
                            Button::new("detached-prev-file")
                                .icon(Icon::new(AssetIconName::ChevronUp))
                                .tooltip(t!("diff.prev_file").to_string())
                                .small()
                                .ghost()
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.step_detached_file(-1, cx);
                                })),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .px_1()
                                .child(file_pos_label),
                        )
                        .child(
                            Button::new("detached-next-file")
                                .icon(Icon::new(AssetIconName::ChevronDown))
                                .tooltip(t!("diff.next_file").to_string())
                                .small()
                                .ghost()
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.step_detached_file(1, cx);
                                })),
                        ),
                )
            })
            .child(
                Button::new("detached-dock-back")
                    .icon(Icon::new(AssetIconName::PanelBottomClose))
                    .label(t!("diff.dock_back").to_string())
                    .tooltip(t!("diff.dock_back").to_string())
                    .small()
                    .with_variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|app, _, _, cx| app.dock_back_self(cx))),
            )
            .child(
                Button::new("detached-toggle-inspector")
                    .icon(Icon::new(AssetIconName::PanelRight))
                    .tooltip(inspector_tooltip)
                    .small()
                    .ghost()
                    .when(inspector_open, |b| b.primary())
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_detached_inspector(cx))),
            );

        if is_native {
            let leading_inset = githunk_ui::ui::titlebar::effective_titlebar_leading_inset(
                cfg!(target_os = "macos"),
                window.is_fullscreen(),
            );
            div()
                .w_full()
                .h_10()
                .flex_shrink_0()
                .child(
                    TitleBar::new()
                        .h_10()
                        .when_some(leading_inset, |bar, inset| bar.pl(inset))
                        .child(
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .pr_2()
                                .child(left)
                                .child(right),
                        ),
                )
                .into_any_element()
        } else {
            div()
                .h(rems(2.5))
                .w_full()
                .px_2p5()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .bg(colors.title_bar)
                .border_b_1()
                .border_color(colors.border)
                .child(left)
                .child(right)
                .into_any_element()
        }
    }

    pub(crate) fn render_detached_diff_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = cx.theme().colors;
        let inspector_open = self
            .detached_diff_host
            .as_ref()
            .map(|ctx| ctx.inspector_open)
            .unwrap_or(false);
        let titlebar = self.render_detached_titlebar(window, cx);
        let compare_bar = self.render_detached_compare_bar(cx);
        let compare_dropdown = self.render_detached_compare_dropdown(window, cx);
        let center = if self.active_tab().is_some_and(|t| {
            t.read(cx).center_view() == githunk_ui::state::repo_tab::CenterView::Graph
        }) {
            let loading = self.active_tab().is_some_and(|t| {
                let tab_ref = t.read(cx);
                tab_ref
                    .comparison_target()
                    .is_some_and(|c| tab_ref.comparison_files_loading(c))
                    || tab_ref
                        .selected_commit()
                        .is_some_and(|oid| tab_ref.commit_files_loading(oid))
            });
            let hint = if loading {
                t!("commit_detail.loading_files").to_string()
            } else {
                t!("diff.select_file_hint").to_string()
            };
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(hint)
                .into_any_element()
        } else {
            self.render_workspace_center(window, cx)
        };
        let inspector_width = self
            .settings_form
            .settings
            .dock
            .right_width
            .map(px)
            .unwrap_or_else(|| rems(ui::INSPECTOR_DEFAULT_WIDTH).to_pixels(window.rem_size()));
        let inspector = inspector_open.then(|| {
            div()
                .w(inspector_width)
                .h_full()
                .flex_shrink_0()
                .min_h_0()
                .overflow_hidden()
                .bg(colors.sidebar)
                .border_l_1()
                .border_color(colors.border)
                .child(self.render_workspace_inspector(window, cx))
        });

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .text_color(colors.foreground)
            .track_focus(&self.focus_handle)
            .key_context("GitHunk")
            .on_key_down(cx.listener(|app, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.to_ascii_lowercase();
                if app
                    .detached_diff_host
                    .as_ref()
                    .is_some_and(|ctx| ctx.open_select.is_some())
                {
                    match key.as_str() {
                        "escape" => {
                            app.close_detached_compare_select(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        "down" => {
                            app.step_detached_compare_highlight(1, cx);
                            cx.stop_propagation();
                            return;
                        }
                        "up" => {
                            app.step_detached_compare_highlight(-1, cx);
                            cx.stop_propagation();
                            return;
                        }
                        "enter" => {
                            app.confirm_detached_compare_highlight(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        _ => {}
                    }
                }
                if (event.keystroke.modifiers.platform || event.keystroke.modifiers.control)
                    && !event.keystroke.modifiers.shift
                    && !event.keystroke.modifiers.alt
                    && key == "w"
                {
                    app.close_detached_diff_window(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|app, _: &CloseDiff, window, cx| {
                if app.close_detached_compare_select(window, cx) {
                    return;
                }
                if app.search_inputs.editor_search_open
                    && app.search_inputs.editor_search_target == EditorSearchTarget::FilePreview
                {
                    app.close_editor_search(window, cx);
                    return;
                }
                if app.is_file_preview_editing(cx) {
                    if !app.file_tree_diff.file_preview_dirty {
                        app.cancel_file_preview_edit(window, cx);
                    }
                    return;
                }
                if app.is_showing_text_diff(cx) {
                    if app.search_inputs.diff_search.is_any_open() {
                        app.close_all_diff_searches(window, cx);
                        return;
                    }
                    if app.search_inputs.diff_search.has_multi_selection() {
                        app.clear_diff_multi_selection(cx);
                        return;
                    }
                    if app.file_tree_diff.diff_blame_enabled {
                        app.reset_blame_view();
                        cx.notify();
                        return;
                    }
                }
                app.close_detached_diff_window(window, cx);
            }))
            .on_action(cx.listener(|app, _: &FocusCommitSearch, window, cx| {
                if app.is_showing_text_diff(cx) {
                    app.open_diff_search(window, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &NextDiffSearchMatch, window, cx| {
                app.step_focused_diff_search(true, window, cx);
            }))
            .on_action(cx.listener(|app, _: &PreviousDiffSearchMatch, window, cx| {
                app.step_focused_diff_search(false, window, cx);
            }))
            .on_action(cx.listener(|app, _: &CloseDiffSearch, window, cx| {
                app.close_focused_diff_search(window, cx);
            }))
            .on_action(
                cx.listener(|app, _: &gpui_kit::component::input::Search, window, cx| {
                    if app.focused_editor_search(window, cx) {
                        let input = app.search_inputs.editor_search_input.clone();
                        AppShell::focus_and_select_all_input(input, window, cx);
                    } else if app.is_showing_file_preview_editor(cx) {
                        app.open_editor_search(EditorSearchTarget::FilePreview, window, cx);
                    } else if app.is_showing_structured_conflict(cx)
                        && app
                            .file_tree_diff
                            .conflict_result_textarea
                            .as_ref()
                            .is_some_and(|e| e.read(cx).focus_handle(cx).is_focused(window))
                    {
                        app.open_editor_search(EditorSearchTarget::ConflictResult, window, cx);
                    } else if app.is_showing_text_diff(cx) {
                        app.open_diff_search(window, cx);
                    } else {
                        cx.propagate();
                    }
                }),
            )
            .on_action(cx.listener(|app, _: &DiffSelectNextMatch, _, cx| {
                app.diff_select_next_occurrence(cx);
            }))
            .on_action(cx.listener(|app, _: &DiffNextHunk, _, cx| {
                if !app.diff_step_hunk(1, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &DiffPrevHunk, _, cx| {
                if !app.diff_step_hunk(-1, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &CodeCursorUp, window, cx| {
                if !app.step_code_cursor(-1, window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &CodeCursorDown, window, cx| {
                if !app.step_code_cursor(1, window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &SaveResolvedConflict, _, cx| {
                if !app.save_active_file_preview_edit(cx) && !app.save_active_resolved_conflict(cx)
                {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &ConflictUndo, window, cx| {
                if !app.conflict_undo(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &ConflictRedo, window, cx| {
                if !app.conflict_redo(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &ZoomIn, window, cx| {
                app.zoom_in(window, cx);
            }))
            .on_action(cx.listener(|app, _: &ZoomOut, window, cx| {
                app.zoom_out(window, cx);
            }))
            .on_action(cx.listener(|app, _: &ZoomReset, window, cx| {
                app.zoom_reset(window, cx);
            }))
            .child(titlebar)
            .child(compare_bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .h_full()
                            .overflow_hidden()
                            .key_context("Workspace")
                            .child(center),
                    )
                    .when_some(inspector, |row, panel| row.child(panel)),
            )
            .children(compare_dropdown)
    }
}

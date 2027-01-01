use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::{FileBlame, oid_hex};
use githunk_diff::DiffMode;
use githunk_plugin_api::ServiceKey;
use githunk_ui::settings::AppSettings;
use githunk_ui::state::repo_tab::{ActiveDiff, Comparison, RepoTab};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::TitleBar;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

fn short_oid(oid: &[u8; 20]) -> String {
    let hex = oid_hex(oid);
    hex.chars().take(7).collect()
}

use crate::shell::{
    AppBootstrapPaths, AppShell, AppTab, BlameCacheEntry, CloseDiff, CloseDiffSearch,
    CodeCursorDown, CodeCursorUp, ConflictRedo, ConflictUndo, DiffNextHunk, DiffPrevHunk,
    DiffSelectNextMatch, EditorSearchTarget, FocusCommitSearch, NextDiffSearchMatch,
    PreviousDiffSearchMatch, SaveResolvedConflict, StartupConfig, ZoomIn, ZoomOut, ZoomReset,
    settings, state, ui,
};

/// Shared plugin service handles copied from the main window's `AppShell` so a
/// detached `AppShell` renders custom diff/preview renderers (Markdown, Image,
/// SVG), mailmap preferences, and author avatars without mounting duplicate
/// plugins.
pub struct SharedParentServices {
    pub diff_renderer_registry: Option<
        Rc<<githunk_plugin_api::DiffRendererRegistryServiceKey as ServiceKey>::Service>,
    >,
    pub mailmap_preference:
        Option<Rc<<githunk_shell_services::MailmapPreferenceKey as ServiceKey>::Service>>,
    pub author_identity:
        Option<Rc<<githunk_plugin_api::AuthorIdentityServiceKey as ServiceKey>::Service>>,
}

/// Runtime metadata marking an [`AppShell`] instance as an isolated detached
/// Repository Diff window.
pub struct DetachedDiffHostContext {
    pub window_id: u64,
    pub source_tab_id: u64,
    pub repo_name: String,
    pub parent: WeakEntity<AppShell>,
    pub tree_open: bool,
    pub is_native_window: bool,
}

/// Snapshot of state captured from the main [`AppShell`] at pop-out time so the
/// detached [`AppShell`] starts fully populated and completely isolated.
pub struct DetachedDiffInit {
    pub window_id: u64,
    pub source_tab_id: u64,
    pub repo_name: String,
    pub parent: WeakEntity<AppShell>,
    pub tab_snapshot: RepoTab,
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
    /// Diff, Blame, File History, Custom Renderer, Conflict, Multi-File, File
    /// Tree, Context Menu, and Search stack.
    pub fn new_detached_diff(
        init: DetachedDiffInit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let host_ctx = DetachedDiffHostContext {
            window_id: init.window_id,
            source_tab_id: init.source_tab_id,
            repo_name: init.repo_name,
            parent: init.parent,
            tree_open: true,
            is_native_window: init.is_native_window,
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
            .push(AppTab::repository(init.source_tab_id, tab_entity));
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

        app.sync_file_tree(cx);
        app.sync_commit_file_tree(cx);
        if app.file_tree_diff.diff_multi_file {
            app.load_active_multi_file_diff(cx);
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

    pub fn toggle_detached_tree(&mut self, cx: &mut Context<Self>) {
        if let Some(ctx) = self.detached_diff_host.as_mut() {
            ctx.tree_open = !ctx.tree_open;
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
                let selected_staged = tab_ref
                    .selected_change()
                    .is_some_and(|c| c.is_staged());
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

    fn detached_context_badge(&self, cx: &App) -> String {
        let Some(tab) = self.active_tab() else {
            return t!("diff.context_working_tree").to_string();
        };
        let tab_ref = tab.read(cx);
        match tab_ref.active_diff_target() {
            Some(ActiveDiff::Commit { oid, .. }) => short_oid(&oid),
            Some(ActiveDiff::Comparison { comparison, .. }) => match comparison {
                Comparison::Commits(pair) => {
                    format!("{}..{}", short_oid(&pair.base), short_oid(&pair.target))
                }
                Comparison::WorkingTree { oid } => {
                    format!("{}..WT", short_oid(&oid))
                }
            },
            _ => t!("diff.context_working_tree").to_string(),
        }
    }

    fn render_detached_titlebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let Some(ctx) = self.detached_diff_host.as_ref() else {
            return div().into_any_element();
        };
        let repo_name = ctx.repo_name.clone();
        let tree_open = ctx.tree_open;
        let is_native = ctx.is_native_window;
        let context_badge = self.detached_context_badge(cx);
        let active_path = self
            .active_tab()
            .and_then(|t| t.read(cx).active_diff_target())
            .map(|target| target.path().display().to_string());
        let (entries, active_idx) = self.detached_file_list(cx);
        let file_count = entries.len();
        let file_pos_label = active_idx
            .map(|i| format!("{}/{}", i + 1, file_count))
            .unwrap_or_else(|| format!("0/{}", file_count));

        let left = div()
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .overflow_hidden()
            .child(
                Button::new("detached-toggle-tree")
                    .icon(Icon::new(AssetIconName::PanelLeft))
                    .tooltip(t!("compare.toggle_tree"))
                    .small()
                    .ghost()
                    .when(tree_open, |b| b.primary())
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_detached_tree(cx))),
            )
            .child(
                Icon::new(AssetIconName::FolderGit2)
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
                    .bg(colors.secondary)
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(context_badge),
            )
            .when_some(active_path, |el, path| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .truncate()
                        .child(path),
                )
            });

        let right = div()
            .flex()
            .items_center()
            .gap_1()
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
                                .tooltip(t!("compare.prev_file"))
                                .xsmall()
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
                                .tooltip(t!("compare.next_file"))
                                .xsmall()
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
                    .label(t!("compare.dock_back"))
                    .tooltip(t!("compare.dock_back_tooltip"))
                    .xsmall()
                    .with_variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|app, _, _, cx| app.dock_back_self(cx))),
            );

        if is_native {
            TitleBar::new()
                .child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .pr_2()
                        .child(left)
                        .child(right),
                )
                .into_any_element()
        } else {
            div()
                .h(rems(2.25))
                .w_full()
                .px_2()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .bg(colors.title_bar)
                .border_b_1()
                .border_color(colors.border)
                .child(left)
                .child(right)
                .into_any_element()
        }
    }

    fn render_detached_file_tree_sidebar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let target = tab.read(cx).active_diff_target();
        let is_working_tree = matches!(target, Some(ActiveDiff::WorkingTree { .. }) | None);

        if is_working_tree {
            let tab_ref = tab.read(cx);
            let changes = tab_ref.changes();
            let busy = tab_ref.busy.is_some();
            let active_op = tab_ref.active_toolbar_op;
            let working_tree_loading = tab_ref.is_working_tree_loading();
            let index = Arc::clone(&self.file_tree_diff.changed_files_index);
            let submodules = tab_ref
                .snapshot
                .as_ref()
                .map(|s| s.submodules.as_slice())
                .unwrap_or(&[]);
            let in_conflict = tab_ref.merge_head().is_some()
                || tab_ref
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.rebase_in_progress)
                || changes.iter().any(|c| c.is_conflict());
            let app_weak = cx.weak_entity();
            let props = ui::FileTreeProps {
                changes,
                submodules,
                in_conflict,
                index,
                busy,
                staging_all: active_op == Some(state::ActiveToolbarOperation::StageAll),
                unstaging_all: active_op == Some(state::ActiveToolbarOperation::UnstageAll),
                discarding_all: active_op == Some(state::ActiveToolbarOperation::DiscardAll),
                working_tree_loading,
                tree: Some(self.file_tree_diff.file_tree.clone()),
                view: self.file_tree_diff.file_tree_view,
                expanded_tree_items: &self.file_tree_diff.expanded_tree_items,
            };
            let callbacks = self.host_adapter.file_tree_callbacks();
            let toolbar = ui::render_changed_files_toolbar(&props, &callbacks, cx);
            let unstaged_expanded = !self.file_tree_diff.wt_unstaged_collapsed;
            let staged_expanded = !self.file_tree_diff.wt_staged_collapsed;
            let unstaged_header = ui::render_change_section_header(
                ui::ChangeSection::Unstaged,
                unstaged_expanded,
                Rc::new({
                    let app = app_weak.clone();
                    move |cx| {
                        app.update(cx, |app, cx| {
                            app.file_tree_diff.wt_unstaged_collapsed =
                                !app.file_tree_diff.wt_unstaged_collapsed;
                            cx.notify();
                        })
                        .ok();
                    }
                }),
                &props,
                &callbacks,
                cx,
            );
            let staged_header = ui::render_change_section_header(
                ui::ChangeSection::Staged,
                staged_expanded,
                Rc::new({
                    let app = app_weak;
                    move |cx| {
                        app.update(cx, |app, cx| {
                            app.file_tree_diff.wt_staged_collapsed =
                                !app.file_tree_diff.wt_staged_collapsed;
                            cx.notify();
                        })
                        .ok();
                    }
                }),
                &props,
                &callbacks,
                cx,
            );
            let panes = vec![
                ui::AccordionPane {
                    id: "detached-wt-unstaged",
                    header: unstaged_header,
                    body: Some(
                        div()
                            .size_full()
                            .child(self.file_tree_diff.unstaged_section_view.clone())
                            .into_any_element(),
                    ),
                    expanded: unstaged_expanded,
                    min_height: 80.0,
                    max_height: None,
                },
                ui::AccordionPane {
                    id: "detached-wt-staged",
                    header: staged_header,
                    body: Some(
                        div()
                            .size_full()
                            .child(self.file_tree_diff.staged_section_view.clone())
                            .into_any_element(),
                    ),
                    expanded: staged_expanded,
                    min_height: 80.0,
                    max_height: None,
                },
            ];
            return div()
                .size_full()
                .min_h_0()
                .flex()
                .flex_col()
                .child(toolbar)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .child(ui::render_accordion_pane_stack(
                            "detached-working-tree-pane-stack",
                            self.file_tree_diff.wt_pane_stack.clone(),
                            panes,
                            window,
                            cx,
                        )),
                )
                .into_any_element();
        }

        // Commit or Comparison file tree: reuse `CommitDetailFilesView` directly.
        let colors = cx.theme().colors;
        let file_count = self.detached_file_list(cx).0.len();
        let is_tree = self.file_tree_diff.commit_file_tree_view == ui::FileTreeView::Tree;
        let all_expanded = self.file_tree_diff.commit_files_all_expanded;
        let header = div()
            .h(rems(2.0))
            .px_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .border_b_1()
            .border_color(colors.border)
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted_foreground)
                    .child(format!("{} ({})", t!("diff.files"), file_count)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .when(is_tree, |el| {
                        el.child(
                            Button::new("detached-commit-expand-all")
                                .icon(Icon::new(if all_expanded {
                                    AssetIconName::ChevronsDownUp
                                } else {
                                    AssetIconName::ChevronsUpDown
                                }))
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.set_all_commit_file_items_expanded(!all_expanded, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("detached-commit-tree-toggle")
                            .icon(Icon::new(if is_tree {
                                AssetIconName::List
                            } else {
                                AssetIconName::FolderTree
                            }))
                            .xsmall()
                            .ghost()
                            .on_click(cx.listener(move |app, _, _, cx| {
                                let next = if is_tree {
                                    ui::FileTreeView::List
                                } else {
                                    ui::FileTreeView::Tree
                                };
                                app.set_commit_file_tree_view(next, cx);
                            })),
                    ),
            );
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(self.file_tree_diff.commit_detail_files_view.clone()),
            )
            .into_any_element()
    }

    pub(crate) fn render_detached_diff_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = cx.theme().colors;
        let tree_open = self
            .detached_diff_host
            .as_ref()
            .is_some_and(|ctx| ctx.tree_open);
        let titlebar = self.render_detached_titlebar(cx);
        let sidebar = tree_open.then(|| {
            div()
                .w(rems(16.0))
                .h_full()
                .flex_shrink_0()
                .min_h_0()
                .overflow_hidden()
                .bg(colors.sidebar)
                .border_r_1()
                .border_color(colors.border)
                .child(self.render_detached_file_tree_sidebar(window, cx))
        });
        let center = self.render_workspace_center(window, cx);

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
            .on_action(
                cx.listener(|app, _: &PreviousDiffSearchMatch, window, cx| {
                    app.step_focused_diff_search(false, window, cx);
                }),
            )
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
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .when_some(sidebar, |row, s| row.child(s))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .h_full()
                            .overflow_hidden()
                            .key_context("Workspace")
                            .child(center),
                    ),
            )
    }
}

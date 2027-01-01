use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::ChangeKind;
use githunk_file_tree::FileTreeView;
use githunk_ui::ui::commit_detail::render_standalone_files_panel;
use githunk_ui::ui::file_tree::{
    ChangedFilesIndex, FileTreeCallbacks, FileTreeProps, all_file_items_expanded,
    build_change_items, build_commit_items, change_expansion_ids, commit_expansion_ids,
    commit_items_all_expanded, render_changed_files, selected_file_id_for_section,
    selected_tree_item_id,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::shell::AppShell;

use super::model::DetachedRepoContext;
use super::repo_window::DetachedRepoDiffWindowView;

impl DetachedRepoDiffWindowView {
    pub(super) fn expand_all_tree_items_initial(&mut self) {
        self.expanded_tree_items = match self.snapshot.context {
            DetachedRepoContext::WorkingTree => change_expansion_ids(&self.snapshot.raw_changes),
            DetachedRepoContext::Commit { .. } | DetachedRepoContext::Comparison { .. } => {
                commit_expansion_ids(&self.snapshot.raw_changes)
            }
        };
    }

    pub(super) fn is_all_tree_expanded(&self) -> bool {
        match self.snapshot.context {
            DetachedRepoContext::WorkingTree => {
                all_file_items_expanded(&self.snapshot.raw_changes, &self.expanded_tree_items)
            }
            DetachedRepoContext::Commit { .. } | DetachedRepoContext::Comparison { .. } => {
                commit_items_all_expanded(&self.snapshot.raw_changes, &self.expanded_tree_items)
            }
        }
    }

    pub fn set_tree_view(&mut self, view: FileTreeView, cx: &mut Context<Self>) {
        if self.tree_view == view {
            return;
        }
        self.tree_view = view;
        self.sync_tree_state(cx);
        if self.multi_file_active() {
            let order = self.multi_file_canonical_order();
            self.diff_state.update(cx, |state, cx| {
                state.reorder_files(&order, cx);
            });
        }
        cx.notify();
    }

    pub fn toggle_tree_view(&mut self, cx: &mut Context<Self>) {
        self.set_tree_view(self.tree_view.toggled(), cx);
    }

    pub fn set_all_tree_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        if expanded {
            self.expand_all_tree_items_initial();
        } else {
            self.expanded_tree_items.clear();
            if matches!(self.snapshot.context, DetachedRepoContext::WorkingTree) {
                self.expanded_tree_items.insert("group:unstaged".into());
                self.expanded_tree_items.insert("group:staged".into());
            }
        }
        self.sync_tree_state(cx);
        cx.notify();
    }

    pub(super) fn sync_tree_state(&mut self, cx: &mut Context<Self>) {
        let items = match self.snapshot.context {
            DetachedRepoContext::WorkingTree => build_change_items(
                &self.snapshot.raw_changes,
                &self.expanded_tree_items,
                self.tree_view,
            ),
            DetachedRepoContext::Commit { .. } | DetachedRepoContext::Comparison { .. } => {
                build_commit_items(
                    &self.snapshot.raw_changes,
                    &self.expanded_tree_items,
                    self.tree_view,
                )
            }
        };
        let selected_id = self.snapshot.path.as_deref().map(|path| {
            match self.snapshot.context {
                DetachedRepoContext::WorkingTree => {
                    selected_file_id_for_section(path, self.snapshot.change_is_staged)
                }
                DetachedRepoContext::Commit { .. } | DetachedRepoContext::Comparison { .. } => {
                    selected_tree_item_id(path, false)
                }
            }
        });
        self.tree_state.update(cx, |tree, cx| {
            tree.set_items(items, cx);
            if let Some(id) = selected_id.as_ref()
                && let Some(idx) = tree.index_of(id)
            {
                tree.set_selected_index(Some(idx), cx);
            }
        });
    }

    pub(super) fn render_file_tree_panel(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let view_weak = cx.weak_entity();
        let app_weak = self.app.clone();
        let window_id = self.window_id;

        let inner: AnyElement = match self.snapshot.context {
            DetachedRepoContext::WorkingTree => {
                let index = Arc::new(ChangedFilesIndex::build(
                    &self.snapshot.raw_changes,
                    &self.expanded_tree_items,
                    self.tree_view,
                ));
                let props = FileTreeProps {
                    changes: &self.snapshot.raw_changes,
                    submodules: &self.snapshot.submodules,
                    in_conflict: self.snapshot.in_conflict,
                    index,
                    busy: self.snapshot.busy,
                    staging_all: false,
                    unstaging_all: false,
                    discarding_all: false,
                    working_tree_loading: false,
                    tree: Some(self.tree_state.clone()),
                    view: self.tree_view,
                    expanded_tree_items: &self.expanded_tree_items,
                };
                let callbacks = FileTreeCallbacks {
                    on_refresh: Rc::new(|_| {}),
                    on_set_view: Rc::new({
                        let view = view_weak.clone();
                        move |next, cx| {
                            let _ = view.update(cx, |v, cx| v.set_tree_view(next, cx));
                        }
                    }),
                    on_set_all_expanded: Rc::new({
                        let view = view_weak.clone();
                        move |expanded, cx| {
                            let _ = view.update(cx, |v, cx| v.set_all_tree_expanded(expanded, cx));
                        }
                    }),
                    on_stage_all: Rc::new({
                        let app = app_weak.clone();
                        move |cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_stage_all(window_id, cx);
                            });
                        }
                    }),
                    on_unstage_all: Rc::new({
                        let app = app_weak.clone();
                        move |cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_unstage_all(window_id, cx);
                            });
                        }
                    }),
                    on_discard_all: Rc::new({
                        let app = app_weak.clone();
                        move |window, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_discard_all(window_id, window, cx);
                            });
                        }
                    }),
                    on_stage_path: Rc::new({
                        let app = app_weak.clone();
                        move |path, unstage, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_stage_file(window_id, path, unstage, cx);
                            });
                        }
                    }),
                    on_stage_dir: Rc::new({
                        let app = app_weak.clone();
                        move |dir, unstage, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_stage_dir(window_id, dir, unstage, cx);
                            });
                        }
                    }),
                    on_select_path: Rc::new({
                        let view = view_weak.clone();
                        move |path, staged, cx| {
                            let _ = view.update(cx, |v, cx| {
                                v.select_working_tree_file(path, staged, cx);
                            });
                        }
                    }),
                    on_discard_path: Rc::new({
                        let app = app_weak.clone();
                        move |path, window, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_discard_file(window_id, path, window, cx);
                            });
                        }
                    }),
                    on_stash_path: Rc::new({
                        let app = app_weak.clone();
                        move |path, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_stash_path(window_id, path, cx);
                            });
                        }
                    }),
                    on_stash_dir: Rc::new({
                        let app = app_weak.clone();
                        move |dir, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_stash_dir(window_id, dir, cx);
                            });
                        }
                    }),
                    on_ignore_pattern: Rc::new({
                        let app = app_weak.clone();
                        move |pattern, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_ignore_pattern(window_id, pattern, cx);
                            });
                        }
                    }),
                    on_append_open_with: Rc::new({
                        let app = app_weak.clone();
                        move |menu, path, window, cx| {
                            AppShell::append_open_with_menu_for_path(
                                app.clone(),
                                menu,
                                path,
                                true,
                                window,
                                cx,
                            )
                        }
                    }),
                    on_copy_path: Rc::new({
                        let app = app_weak.clone();
                        move |path, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_copy_path(window_id, path, cx);
                            });
                        }
                    }),
                    on_create_patch: Rc::new({
                        let app = app_weak.clone();
                        move |path, staged, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_create_patch(window_id, path, staged, cx);
                            });
                        }
                    }),
                    on_delete_path: Rc::new({
                        let app = app_weak.clone();
                        move |path, window, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_delete_path(window_id, path, window, cx);
                            });
                        }
                    }),
                    on_resolve_submodule_conflict: Rc::new({
                        let app = app_weak;
                        move |path, resolution, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_resolve_submodule_conflict(
                                    window_id, path, resolution, cx,
                                );
                            });
                        }
                    }),
                };
                render_changed_files(props, callbacks, cx).into_any_element()
            }
            DetachedRepoContext::Commit { .. } | DetachedRepoContext::Comparison { .. } => {
                let statuses: Arc<HashMap<PathBuf, ChangeKind>> = Arc::new(
                    self.snapshot
                        .raw_changes
                        .iter()
                        .map(|file| {
                            let kind = file
                                .staged
                                .or(file.unstaged)
                                .unwrap_or(ChangeKind::Modified);
                            (file.path.clone(), kind)
                        })
                        .collect(),
                );
                let all_expanded = self.is_all_tree_expanded();
                render_standalone_files_panel(
                    self.tree_state.clone(),
                    &self.snapshot.raw_changes,
                    statuses,
                    false,
                    self.tree_view,
                    all_expanded,
                    Rc::new({
                        let view = view_weak.clone();
                        move |next, cx| {
                            let _ = view.update(cx, |v, cx| v.set_tree_view(next, cx));
                        }
                    }),
                    Rc::new({
                        let view = view_weak.clone();
                        move |expanded, cx| {
                            let _ = view.update(cx, |v, cx| v.set_all_tree_expanded(expanded, cx));
                        }
                    }),
                    Rc::new({
                        let app = app_weak.clone();
                        move |menu, path, window, cx| {
                            AppShell::append_open_with_menu_for_path(
                                app.clone(),
                                menu,
                                path,
                                true,
                                window,
                                cx,
                            )
                        }
                    }),
                    Rc::new({
                        let app = app_weak;
                        move |path, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.detached_repo_copy_path(window_id, path, cx);
                            });
                        }
                    }),
                    Rc::new({
                        let view = view_weak;
                        move |path, _window, cx| {
                            let _ = view.update(cx, |v, cx| {
                                v.select_commit_or_comparison_file(path, cx);
                            });
                        }
                    }),
                    cx,
                )
            }
        };

        div()
            .id("detached-repo-file-tree")
            .w(px(280.0))
            .flex_shrink_0()
            .h_full()
            .border_r_1()
            .border_color(colors.border)
            .child(inner)
            .into_any_element()
    }
}

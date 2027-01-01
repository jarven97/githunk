use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use githunk_core::ChangeKind;
use githunk_file_tree::FileTreeView;
use githunk_ui::ui::file_tree::{
    all_file_items_expanded, build_change_items, build_commit_items, change_expansion_ids,
    commit_expansion_ids, commit_items_all_expanded, file_selection_from_item_id,
    path_from_file_tree_id, render_tree_item_icon, selected_file_id_for_section,
    selected_tree_item_id,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::tree::Tree;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::shell::AppShell;

use super::model::{DetachedRepoContext, DetachedRepoFileEntry, DetachedRepoFileKind};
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

    pub fn toggle_tree_view(&mut self, cx: &mut Context<Self>) {
        self.tree_view = self.tree_view.toggled();
        self.sync_tree_state(cx);
        cx.notify();
    }

    pub fn toggle_expand_all_tree(&mut self, cx: &mut Context<Self>) {
        if self.is_all_tree_expanded() {
            self.expanded_tree_items.clear();
            if matches!(self.snapshot.context, DetachedRepoContext::WorkingTree) {
                self.expanded_tree_items.insert("group:unstaged".into());
                self.expanded_tree_items.insert("group:staged".into());
            }
        } else {
            self.expand_all_tree_items_initial();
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
        let is_working_tree = matches!(self.snapshot.context, DetachedRepoContext::WorkingTree);
        let total = self.snapshot.files.len();
        let all_expanded = self.is_all_tree_expanded();
        let (view_icon, view_label) = match self.tree_view {
            FileTreeView::Tree => (
                AssetIconName::FolderTree,
                t!("files.list_view").to_string(),
            ),
            FileTreeView::List => (AssetIconName::List, t!("files.tree_view").to_string()),
        };
        let (expand_icon, expand_label) = if all_expanded {
            (
                AssetIconName::ChevronsUp,
                t!("files.collapse_all").to_string(),
            )
        } else {
            (
                AssetIconName::ChevronsDown,
                t!("files.expand_all").to_string(),
            )
        };

        let unstaged_count = self
            .snapshot
            .files
            .iter()
            .filter(|f| f.kind == DetachedRepoFileKind::WorkingTreeUnstaged)
            .count();
        let staged_count = self
            .snapshot
            .files
            .iter()
            .filter(|f| f.kind == DetachedRepoFileKind::WorkingTreeStaged)
            .count();

        let status_map: Rc<HashMap<(PathBuf, bool), ChangeKind>> = Rc::new(
            self.snapshot
                .files
                .iter()
                .map(|f| {
                    (
                        (f.path.clone(), f.kind == DetachedRepoFileKind::WorkingTreeStaged),
                        f.status,
                    )
                })
                .collect(),
        );
        let entries_by_key: Rc<HashMap<(PathBuf, bool), DetachedRepoFileEntry>> = Rc::new(
            self.snapshot
                .files
                .iter()
                .map(|f| {
                    (
                        (f.path.clone(), f.kind == DetachedRepoFileKind::WorkingTreeStaged),
                        f.clone(),
                    )
                })
                .collect(),
        );

        let view_weak = cx.weak_entity();
        let app_weak = self.app.clone();
        let window_id = self.window_id;
        let tree_state = self.tree_state.clone();
        let busy = self.snapshot.busy;

        let header = div()
            .h_9()
            .flex_shrink_0()
            .px_2p5()
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t!("files.changed_count", count = total).to_string()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .child(
                        Button::new("detached-tree-toggle-view")
                            .icon(Icon::new(view_icon))
                            .ghost()
                            .xsmall()
                            .tooltip(view_label.clone())
                            .accessibility_label(view_label)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.toggle_tree_view(cx);
                            })),
                    )
                    .child(
                        Button::new("detached-tree-expand-all")
                            .icon(Icon::new(expand_icon))
                            .ghost()
                            .xsmall()
                            .disabled(total == 0)
                            .tooltip(expand_label.clone())
                            .accessibility_label(expand_label)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.toggle_expand_all_tree(cx);
                            })),
                    ),
            );

        let entries_for_row = Rc::clone(&entries_by_key);
        let status_for_row = Rc::clone(&status_map);
        let view_for_row = view_weak.clone();
        let app_for_row = app_weak.clone();
        let tree_for_row = tree_state.clone();

        let entries_for_menu = entries_by_key;
        let app_for_menu = app_weak;

        let tree_widget = Tree::new(&tree_state, move |_, entry, _, window, cx| {
            let item = entry.item();
            let id = item.id.clone();
            let is_folder = entry.is_folder();
            let colors = cx.theme().colors;
            let effective_depth = if is_working_tree {
                entry.depth().saturating_sub(1)
            } else {
                entry.depth()
            };
            let padding =
                gpui_kit::rems(0.5 * (effective_depth + 1) as f32).to_pixels(window.rem_size());
            let disclosure = if is_folder {
                Icon::new(if entry.is_expanded() {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size_3()
                .text_color(colors.muted_foreground)
                .into_any_element()
            } else {
                div().size_3().into_any_element()
            };

            // WorkingTree section group header rows
            if id == "group:unstaged" || id == "group:staged" {
                let is_staged_group = id == "group:staged";
                let label = if is_staged_group {
                    t!("files.staged").to_string()
                } else {
                    t!("files.unstaged").to_string()
                };
                let count = if is_staged_group {
                    staged_count
                } else {
                    unstaged_count
                };
                return ListItem::new(id)
                    .h_7()
                    .px_2()
                    .bg(colors.muted.opacity(0.42))
                    .border_y_1()
                    .border_color(colors.sidebar_border)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(disclosure)
                            .child(div().flex_1().min_w_0().truncate().child(label))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_xs()
                                    .bg(colors.background.opacity(0.65))
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(count.to_string()),
                            ),
                    );
            }

            // WorkingTree empty section placeholders
            if id == "empty:unstaged" || id == "empty:staged" {
                let empty_label = if id == "empty:staged" {
                    t!("files.empty_staged").to_string()
                } else {
                    t!("files.empty_unstaged").to_string()
                };
                return ListItem::new(id)
                    .disabled(true)
                    .h_8()
                    .pl(padding)
                    .pr_2()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(colors.muted_foreground.opacity(0.8))
                            .child(empty_label),
                    );
            }

            // File or directory row
            let resolved = resolve_tree_item_path(&id, is_working_tree);
            let file_key = resolved.clone().filter(|_| !is_folder);
            let icon_path = resolved.as_ref().map(|(p, _)| p.as_path());
            let is_dark = cx.theme().is_dark();
            let type_icon = render_tree_item_icon(
                icon_path,
                is_folder,
                entry.is_expanded(),
                colors,
                is_dark,
                cx,
            );
            let text_color = if is_folder {
                colors.muted_foreground
            } else {
                colors.foreground
            };

            let row_group = format!("detached-file-row:{id}");
            let mut contents = div()
                .group(row_group.clone())
                .flex()
                .flex_row()
                .w_full()
                .min_w_0()
                .items_center()
                .gap_1()
                .text_xs()
                .child(disclosure)
                .child(type_icon)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(text_color)
                        .child(item.label.clone()),
                );

            if let Some((path, staged)) = &file_key {
                if is_working_tree {
                    let stage_label = if *staged {
                        t!("diff.unstage").to_string()
                    } else {
                        t!("diff.stage").to_string()
                    };
                    let app_stage = app_for_row.clone();
                    let path_stage = path.clone();
                    let unstage = *staged;
                    contents = contents.child(
                        div().flex_shrink_0().child(
                            Button::new(format!("detached-stage:{id}"))
                                .icon(Icon::new(if unstage {
                                    IconName::Minus
                                } else {
                                    IconName::Plus
                                }))
                                .xsmall()
                                .ghost()
                                .disabled(busy)
                                .opacity(0.0)
                                .group_hover(row_group, |style| style.opacity(1.0))
                                .tooltip(stage_label.clone())
                                .accessibility_label(stage_label)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    let p = path_stage.clone();
                                    app_stage
                                        .update(cx, |app, cx| {
                                            app.detached_repo_stage_file(window_id, p, unstage, cx);
                                        })
                                        .ok();
                                }),
                        ),
                    );
                }
                if let Some(status) = status_for_row.get(&(path.clone(), *staged)).copied() {
                    let (badge, badge_color) = status_badge(status, *staged, is_working_tree, colors);
                    contents = contents.child(
                        div()
                            .w_5()
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(badge_color)
                            .child(badge),
                    );
                }
            }

            ListItem::new(id.clone())
                .pl(padding)
                .pr_2()
                .when_some(file_key, |row, key| {
                    let view_click = view_for_row.clone();
                    let entries = Rc::clone(&entries_for_row);
                    let tree_click = tree_for_row.clone();
                    let sel_id = id.clone();
                    row.on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        if let Some(file_entry) = entries.get(&key).cloned() {
                            let _ = view_click.update(cx, |view, cx| {
                                view.select_file_entry(file_entry, cx);
                            });
                        }
                        tree_click.update(cx, |tree, cx| {
                            if let Some(index) = tree.index_of(&sel_id) {
                                tree.set_selected_index(Some(index), cx);
                            }
                        });
                    })
                })
                .child(contents)
        })
        .context_menu(move |_, entry, menu, _window, _cx| {
            if entry.is_folder() {
                return menu;
            }
            let id = &entry.item().id;
            let Some((path, staged)) = resolve_tree_item_path(id, is_working_tree) else {
                return menu;
            };
            let has_entry = entries_for_menu.contains_key(&(path.clone(), staged));
            if !has_entry {
                return menu;
            }
            build_detached_tree_context_menu(
                menu,
                app_for_menu.clone(),
                window_id,
                path,
                staged,
                is_working_tree,
            )
        })
        .size_full();

        div()
            .id("detached-repo-file-tree")
            .w(px(260.0))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(colors.sidebar)
            .text_color(colors.sidebar_foreground)
            .border_r_1()
            .border_color(colors.border)
            .child(header)
            .child(div().flex_1().min_h_0().min_w_0().child(tree_widget))
            .into_any_element()
    }
}

fn resolve_tree_item_path(id: &str, is_working_tree: bool) -> Option<(PathBuf, bool)> {
    if is_working_tree {
        if let Some((path, staged)) = file_selection_from_item_id(id) {
            return Some((path, staged));
        }
        if let Some(path) = id.strip_prefix("dir:unstaged:") {
            return Some((PathBuf::from(path), false));
        }
        if let Some(path) = id.strip_prefix("dir:staged:") {
            return Some((PathBuf::from(path), true));
        }
        None
    } else {
        path_from_file_tree_id(id).map(|p| (p, false))
    }
}

fn status_badge(
    kind: ChangeKind,
    staged: bool,
    is_working_tree: bool,
    colors: ThemeColor,
) -> (&'static str, Hsla) {
    if is_working_tree {
        if kind == ChangeKind::Conflict {
            return ("!", colors.danger);
        }
        if staged {
            return ("S", colors.success);
        }
        return ("U", colors.warning);
    }
    match kind {
        ChangeKind::Added | ChangeKind::Untracked => ("A", colors.success),
        ChangeKind::Deleted => ("D", colors.danger),
        ChangeKind::Conflict => ("!", colors.danger),
        ChangeKind::Modified | ChangeKind::TypeChanged => ("M", colors.warning),
    }
}

fn build_detached_tree_context_menu(
    mut menu: PopupMenu,
    app: WeakEntity<AppShell>,
    window_id: u64,
    path: PathBuf,
    staged: bool,
    is_working_tree: bool,
) -> PopupMenu {
    if is_working_tree {
        let stage_label = if staged {
            t!("diff.unstage").to_string()
        } else {
            t!("diff.stage").to_string()
        };
        menu = menu.item(PopupMenuItem::new(stage_label).on_click({
            let app = app.clone();
            let path = path.clone();
            move |_, _, cx| {
                app.update(cx, |app, cx| {
                    app.detached_repo_stage_file(window_id, path.clone(), staged, cx);
                })
                .ok();
            }
        }));
        if !staged {
            menu = menu.item(
                PopupMenuItem::new(t!("files.discard_changes").to_string()).on_click({
                    let app = app.clone();
                    let path = path.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| {
                            app.detached_repo_discard_file(window_id, path.clone(), window, cx);
                        })
                        .ok();
                    }
                }),
            );
        }
        menu = menu.separator();
    }

    menu = menu
        .item(
            PopupMenuItem::new(t!("files.copy_path").to_string()).on_click({
                let app = app.clone();
                let path = path.clone();
                move |_, _, cx| {
                    app.update(cx, |app, cx| {
                        app.detached_repo_copy_path(window_id, path.clone(), cx);
                    })
                    .ok();
                }
            }),
        )
        .item(
            PopupMenuItem::new(t!("files.open_file").to_string()).on_click({
                let app = app.clone();
                let path = path.clone();
                move |_, _, cx| {
                    app.update(cx, |app, cx| {
                        app.detached_repo_open_default(window_id, path.clone(), false, cx);
                    })
                    .ok();
                }
            }),
        );

    #[cfg(not(target_family = "wasm"))]
    {
        menu = menu.item(
            PopupMenuItem::new(t!("files.reveal_in_file_manager").to_string()).on_click({
                let app = app;
                let path = path;
                move |_, _, cx| {
                    app.update(cx, |app, cx| {
                        app.detached_repo_open_default(window_id, path.clone(), true, cx);
                    })
                    .ok();
                }
            }),
        );
    }

    menu
}

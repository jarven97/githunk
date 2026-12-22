mod rows;
mod sections;

pub use self::sections::{
    render_change_section_body, render_change_section_header, render_change_section_pane,
    render_changed_files_toolbar,
};

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::{FileChange, SubmoduleConflictResolution};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tree::{Tree, TreeState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, SharedString, Window, div, px, relative};

use crate::tree_builder::{
    ChangeSection, ChangeStatus, ChangedFilesIndex, FileTreeView, section_from_empty_id,
    section_from_group_id, section_from_path_id,
};

pub type FileTreeActionCallback = Rc<dyn Fn(&mut App)>;
pub type FileTreeWindowActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type FileTreeViewCallback = Rc<dyn Fn(FileTreeView, &mut App)>;
pub type FileTreeBoolCallback = Rc<dyn Fn(bool, &mut App)>;
pub type FileTreePathCallback = Rc<dyn Fn(PathBuf, &mut App)>;
pub type FileTreeWindowPathCallback = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub type FileTreePathFlagCallback = Rc<dyn Fn(PathBuf, bool, &mut App)>;
pub type FileTreeStringCallback = Rc<dyn Fn(String, &mut App)>;
pub type FileTreeOpenWithMenuCallback =
    Rc<dyn Fn(PopupMenu, PathBuf, &mut Window, &mut gpui_kit::Context<PopupMenu>) -> PopupMenu>;
pub type FileTreeSubmoduleConflictCallback =
    Rc<dyn Fn(PathBuf, SubmoduleConflictResolution, &mut App)>;

pub struct FileTreeProps<'a> {
    pub changes: &'a [FileChange],
    pub submodules: &'a [String],
    pub in_conflict: bool,
    pub index: Arc<ChangedFilesIndex>,
    pub busy: bool,
    pub staging_all: bool,
    pub unstaging_all: bool,
    pub discarding_all: bool,
    pub working_tree_loading: bool,
    pub tree: Option<Entity<TreeState>>,
    pub view: FileTreeView,
    pub expanded_tree_items: &'a HashSet<SharedString>,
}

pub struct FileTreeCallbacks {
    pub on_refresh: FileTreeActionCallback,
    pub on_set_view: FileTreeViewCallback,
    pub on_set_all_expanded: FileTreeBoolCallback,
    pub on_stage_all: FileTreeActionCallback,
    pub on_unstage_all: FileTreeActionCallback,
    pub on_discard_all: FileTreeWindowActionCallback,
    pub on_stage_path: FileTreePathFlagCallback,
    pub on_stage_dir: FileTreePathFlagCallback,
    pub on_select_path: FileTreePathFlagCallback,
    pub on_discard_path: FileTreeWindowPathCallback,
    pub on_stash_path: FileTreePathCallback,
    pub on_stash_dir: FileTreePathCallback,
    pub on_ignore_pattern: FileTreeStringCallback,
    pub on_append_open_with: FileTreeOpenWithMenuCallback,
    pub on_copy_path: FileTreePathCallback,
    pub on_create_patch: FileTreePathFlagCallback,
    pub on_delete_path: FileTreeWindowPathCallback,
    pub on_resolve_submodule_conflict: FileTreeSubmoduleConflictCallback,
}

pub fn render_changed_files(
    props: FileTreeProps<'_>,
    callbacks: FileTreeCallbacks,
    cx: &App,
) -> impl IntoElement {
    let total = props.changes.len();
    let busy = props.busy;
    let staging_all = props.staging_all;
    let unstaging_all = props.unstaging_all;
    let discarding_all = props.discarding_all;
    let working_tree_loading = props.working_tree_loading;
    let view = props.view;
    let in_conflict = props.in_conflict;
    let (conflicted_paths, conflicted_submodules) = conflict_sets(props.changes, props.submodules);
    let index = Arc::clone(&props.index);
    let section_counts = [index.unstaged_count, index.staged_count];

    let colors = cx.theme().colors;
    let Some(tree_state) = props.tree else {
        return div().size_full();
    };
    let all_expanded = index.all_expanded;
    let (view_icon, view_label) = match view {
        FileTreeView::Tree => (
            AssetIconName::FolderTree,
            rust_i18n::t!("files.list_view").to_string(),
        ),
        FileTreeView::List => (
            AssetIconName::List,
            rust_i18n::t!("files.tree_view").to_string(),
        ),
    };
    let (expansion_icon, expansion_label) = if all_expanded {
        (
            AssetIconName::ChevronsUp,
            rust_i18n::t!("files.collapse_all").to_string(),
        )
    } else {
        (
            AssetIconName::ChevronsDown,
            rust_i18n::t!("files.expand_all").to_string(),
        )
    };
    let on_refresh = callbacks.on_refresh;
    let on_set_view = callbacks.on_set_view;
    let on_set_all_expanded = callbacks.on_set_all_expanded;
    let on_stage_all = callbacks.on_stage_all;
    let on_unstage_all = callbacks.on_unstage_all;
    let on_discard_all = callbacks.on_discard_all;
    let on_stage_path = callbacks.on_stage_path;
    let on_stage_dir = callbacks.on_stage_dir;
    let on_select_path = callbacks.on_select_path;
    let on_discard_path = callbacks.on_discard_path;
    let on_stash_path = callbacks.on_stash_path;
    let on_stash_dir = callbacks.on_stash_dir;
    let on_ignore_pattern = callbacks.on_ignore_pattern;
    let on_append_open_with = callbacks.on_append_open_with;
    let on_copy_path = callbacks.on_copy_path;
    let on_create_patch = callbacks.on_create_patch;
    let on_delete_path = callbacks.on_delete_path;

    let _ = on_refresh;

    div()
        .size_full()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .flex()
        .flex_col()
        .child(
            div()
                .h_9()
                .flex_shrink_0()
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .child(if working_tree_loading {
                    div().flex_1().min_w_0().child(
                        Skeleton::new()
                            .w(px(96.0))
                            .h(px(12.0))
                            .rounded_sm()
                            .secondary(),
                    )
                } else {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(rust_i18n::t!("files.changed_count", count = total).to_string())
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .child(
                            Button::new("toggle-changed-files-view")
                                .icon(Icon::new(view_icon))
                                .small()
                                .ghost()
                                .accessibility_label(view_label.clone())
                                .tooltip(view_label)
                                .on_click(move |_, _, cx| on_set_view(view.toggled(), cx)),
                        )
                        .child(
                            Button::new("toggle-all-file-items")
                                .icon(Icon::new(expansion_icon))
                                .small()
                                .ghost()
                                .disabled(busy || total == 0)
                                .accessibility_label(expansion_label.clone())
                                .tooltip(expansion_label)
                                .on_click(move |_, _, cx| on_set_all_expanded(!all_expanded, cx)),
                        )
                        .child(
                            Button::new("discard-all-changes")
                                .icon(Icon::new(AssetIconName::Trash))
                                .small()
                                .ghost()
                                .loading(discarding_all)
                                .disabled(busy || total == 0)
                                .accessibility_label(rust_i18n::t!("files.discard_all").to_string())
                                .tooltip(rust_i18n::t!("files.discard_all").to_string())
                                .on_click(move |_, window, cx| on_discard_all(window, cx)),
                        ),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .when(working_tree_loading, |this| {
                    this.child(file_list_skeleton())
                })
                .when(!working_tree_loading, |this| {
                    let on_stage_all_menu = on_stage_all.clone();
                    let on_unstage_all_menu = on_unstage_all.clone();
                    let row_ctx = rows::ChangeRowCallbacks {
                        busy,
                        tree_state: tree_state.clone(),
                        conflicted_paths: Rc::clone(&conflicted_paths),
                        on_stage_path: on_stage_path.clone(),
                        on_stage_dir: on_stage_dir.clone(),
                        on_select_path: on_select_path.clone(),
                    };
                    let menu_ctx = rows::ChangeMenuCallbacks {
                        conflicted_paths: Rc::clone(&conflicted_paths),
                        conflicted_submodules: Rc::clone(&conflicted_submodules),
                        on_stage_path: on_stage_path.clone(),
                        on_stage_dir: on_stage_dir.clone(),
                        on_stash_dir: on_stash_dir.clone(),
                        on_discard_path: on_discard_path.clone(),
                        on_stash_path: on_stash_path.clone(),
                        on_ignore_pattern: on_ignore_pattern.clone(),
                        on_append_open_with: on_append_open_with.clone(),
                        on_copy_path: on_copy_path.clone(),
                        on_create_patch: on_create_patch.clone(),
                        on_delete_path: on_delete_path.clone(),
                        on_resolve_submodule_conflict: callbacks
                            .on_resolve_submodule_conflict
                            .clone(),
                    };
                    this.child(
                        Tree::new(&tree_state.clone(), move |_, entry, _, window, cx| {
                            let item = entry.item();
                            let id = item.id.clone();
                            let is_folder = entry.is_folder();
                            let colors = cx.theme().colors;
                            let effective_depth = entry.depth().saturating_sub(1);
                            let padding = gpui_kit::rems(0.5 * (effective_depth + 1) as f32)
                                .to_pixels(window.rem_size());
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

                            if let Some(section) = section_from_group_id(&id) {
                                let count = section_counts[section as usize];
                                let label = section_title(section, in_conflict);
                                let mut actions =
                                    div().flex_shrink_0().flex().items_center().gap_1();
                                if count > 0 {
                                    let (action_id, action_label, action_icon, action_loading) =
                                        match section {
                                            ChangeSection::Unstaged => (
                                                "stage-all-changes",
                                                rust_i18n::t!("files.stage_all").to_string(),
                                                IconName::Plus,
                                                staging_all,
                                            ),
                                            ChangeSection::Staged => (
                                                "unstage-all-changes",
                                                rust_i18n::t!("files.unstage_all").to_string(),
                                                IconName::Minus,
                                                unstaging_all,
                                            ),
                                        };
                                    let on_stage_all = on_stage_all.clone();
                                    let on_unstage_all = on_unstage_all.clone();
                                    actions = actions.child(
                                        Button::new(action_id)
                                            .icon(Icon::new(action_icon))
                                            .small()
                                            .ghost()
                                            .loading(action_loading)
                                            .disabled(busy)
                                            .accessibility_label(action_label.clone())
                                            .tooltip(action_label)
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                match section {
                                                    ChangeSection::Unstaged => on_stage_all(cx),
                                                    ChangeSection::Staged => on_unstage_all(cx),
                                                }
                                            }),
                                    );
                                }
                                return ListItem::new(id)
                                    .accessibility_label(format!("{label} ({count})"))
                                    .h_8()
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
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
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
                                            )
                                            .child(actions),
                                    );
                            }

                            if let Some(section) = section_from_empty_id(&id) {
                                let empty_label = section_empty_title(section, in_conflict);
                                return ListItem::new(id)
                                    .disabled(true)
                                    .h_10()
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

                            let section =
                                section_from_path_id(&id).unwrap_or(ChangeSection::Unstaged);
                            rows::render_change_item_row(
                                entry,
                                effective_depth,
                                section,
                                &row_ctx,
                                window,
                                cx,
                            )
                        })
                        .context_menu(move |_, entry, menu, window, cx| {
                            let id = &entry.item().id;
                            if let Some(section) = section_from_group_id(id) {
                                let count = section_counts[section as usize];
                                if count == 0 {
                                    return menu;
                                }
                                return match section {
                                    ChangeSection::Unstaged => menu.item(
                                        PopupMenuItem::new(
                                            rust_i18n::t!("files.stage_all").to_string(),
                                        )
                                        .on_click({
                                            let on_stage_all = on_stage_all_menu.clone();
                                            move |_, _, cx| on_stage_all(cx)
                                        }),
                                    ),
                                    ChangeSection::Staged => menu.item(
                                        PopupMenuItem::new(
                                            rust_i18n::t!("files.unstage_all").to_string(),
                                        )
                                        .on_click({
                                            let on_unstage_all = on_unstage_all_menu.clone();
                                            move |_, _, cx| on_unstage_all(cx)
                                        }),
                                    ),
                                };
                            }
                            let section =
                                section_from_path_id(id).unwrap_or(ChangeSection::Unstaged);
                            rows::build_change_item_context_menu(
                                entry, section, menu, &menu_ctx, window, cx,
                            )
                        })
                        .size_full(),
                    )
                }),
        )
}

fn status_color(status: ChangeStatus, colors: ThemeColor) -> gpui_kit::Hsla {
    match status {
        ChangeStatus::Staged => colors.success,
        ChangeStatus::Unstaged => colors.warning,
        ChangeStatus::Conflicted => colors.danger,
    }
}

fn section_title(section: ChangeSection, in_conflict: bool) -> String {
    match (section, in_conflict) {
        (ChangeSection::Unstaged, true) => rust_i18n::t!("files.conflicted").to_string(),
        (ChangeSection::Staged, true) => rust_i18n::t!("files.resolved").to_string(),
        (ChangeSection::Unstaged, false) => rust_i18n::t!("files.unstaged").to_string(),
        (ChangeSection::Staged, false) => rust_i18n::t!("files.staged").to_string(),
    }
}

fn section_empty_title(section: ChangeSection, in_conflict: bool) -> String {
    match (section, in_conflict) {
        (ChangeSection::Unstaged, true) => rust_i18n::t!("files.empty_conflicted").to_string(),
        (ChangeSection::Staged, true) => rust_i18n::t!("files.empty_resolved").to_string(),
        (ChangeSection::Unstaged, false) => rust_i18n::t!("files.empty_unstaged").to_string(),
        (ChangeSection::Staged, false) => rust_i18n::t!("files.empty_staged").to_string(),
    }
}

fn conflict_sets(
    changes: &[FileChange],
    submodules: &[String],
) -> (Rc<HashSet<PathBuf>>, Rc<HashSet<PathBuf>>) {
    let mut conflicted_paths = HashSet::new();
    let mut conflicted_submodules = HashSet::new();
    let submodule_set: HashSet<&Path> = submodules.iter().map(Path::new).collect();
    for change in changes {
        if change.is_conflict() {
            conflicted_paths.insert(change.path.clone());
            if submodule_set.contains(change.path.as_path()) {
                conflicted_submodules.insert(change.path.clone());
            }
        }
    }
    (Rc::new(conflicted_paths), Rc::new(conflicted_submodules))
}

fn prepend_submodule_conflict_menu_items(
    menu: PopupMenu,
    path: &Path,
    on_resolve: &FileTreeSubmoduleConflictCallback,
) -> PopupMenu {
    menu.item(
        PopupMenuItem::new(rust_i18n::t!("conflict.accept_current").to_string()).on_click({
            let on_resolve = on_resolve.clone();
            let path = path.to_path_buf();
            move |_, _, cx| on_resolve(path.clone(), SubmoduleConflictResolution::Current, cx)
        }),
    )
    .item(
        PopupMenuItem::new(rust_i18n::t!("conflict.accept_incoming").to_string()).on_click({
            let on_resolve = on_resolve.clone();
            let path = path.to_path_buf();
            move |_, _, cx| on_resolve(path.clone(), SubmoduleConflictResolution::Incoming, cx)
        }),
    )
    .item(
        PopupMenuItem::new(rust_i18n::t!("conflict.submodule_use_worktree").to_string()).on_click(
            {
                let on_resolve = on_resolve.clone();
                let path = path.to_path_buf();
                move |_, _, cx| {
                    on_resolve(path.clone(), SubmoduleConflictResolution::WorkingTree, cx)
                }
            },
        ),
    )
    .separator()
}

fn file_list_skeleton() -> impl IntoElement {
    div()
        .debug_selector(|| "file-tree-loading".into())
        .size_full()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .child(
            div()
                .h_8()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Skeleton::new()
                        .w(px(12.0))
                        .h(px(12.0))
                        .rounded_sm()
                        .secondary(),
                )
                .child(Skeleton::new().w(px(72.0)).h(px(12.0)).rounded_sm()),
        )
        .children((0..12).map(|row| {
            let width = 0.40 + ((row * 5) % 5) as f32 * 0.08;
            div().h_8().pl(px(20.0)).pr_2().flex().items_center().child(
                Skeleton::new()
                    .w(relative(width))
                    .h(px(12.0))
                    .rounded_sm()
                    .secondary(),
            )
        }))
}

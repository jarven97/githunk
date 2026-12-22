use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::{ChangeKind, FileChange, SearchOptions};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{
    Input, InputGroup, InputGroupAddon, InputGroupAddonAlignment, InputGroupButton, InputState,
};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::tree::{Tree, TreeState};
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, IconName, Selectable as _, Sizable, ThemeColor,
};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Hsla, Window, div};

use crate::icon_plugin::render_tree_item_icon;
use crate::tree_builder::{FileTreeView, file_path_from_tree_id, folder_path_from_tree_id};

pub type RepoFilesActionCallback = Rc<dyn Fn(&mut App)>;
pub type RepoFilesViewCallback = Rc<dyn Fn(FileTreeView, &mut App)>;
pub type RepoFilesBoolCallback = Rc<dyn Fn(bool, &mut App)>;
pub type RepoFilesPathCallback = Rc<dyn Fn(PathBuf, &mut App)>;
pub type RepoFilesOpenWithMenuCallback =
    Rc<dyn Fn(PopupMenu, PathBuf, &mut Window, &mut gpui_kit::Context<PopupMenu>) -> PopupMenu>;
pub type RepoFilesSearchOptionsCallback = Rc<dyn Fn(SearchOptions, &mut App)>;

pub struct RepoFilesProps<'a> {
    pub files: &'a [PathBuf],
    pub status_maps: Arc<ChangeStatusMaps>,
    pub all_expanded: bool,
    pub tree: Entity<TreeState>,
    pub search_input: Entity<InputState>,
    pub search_options: SearchOptions,
    pub search_error: Option<&'a str>,
    pub view: FileTreeView,
    pub busy: bool,
    pub refreshing: bool,
}

pub struct RepoFilesCallbacks {
    pub on_refresh: RepoFilesActionCallback,
    pub on_set_view: RepoFilesViewCallback,
    pub on_set_all_expanded: RepoFilesBoolCallback,
    pub on_set_search_options: RepoFilesSearchOptionsCallback,
    pub on_select_file: RepoFilesPathCallback,
    pub on_append_open_with: RepoFilesOpenWithMenuCallback,
    pub on_copy_path: RepoFilesPathCallback,
}

/// Resolves the VS Code-style effective Git status for a changed file.
pub fn effective_change_kind(change: &FileChange) -> Option<ChangeKind> {
    if change.unstaged == Some(ChangeKind::Conflict) || change.staged == Some(ChangeKind::Conflict)
    {
        return Some(ChangeKind::Conflict);
    }
    change.unstaged.or(change.staged)
}

/// Returns the single-letter VS Code Git status badge for a change kind.
pub const fn change_status_letter(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Conflict => "!",
        ChangeKind::Untracked => "U",
        ChangeKind::Added => "A",
        ChangeKind::Deleted => "D",
        ChangeKind::Modified => "M",
        ChangeKind::TypeChanged => "T",
    }
}

fn change_status_priority(kind: ChangeKind) -> u8 {
    match kind {
        ChangeKind::Conflict => 5,
        ChangeKind::Deleted => 4,
        ChangeKind::Modified | ChangeKind::TypeChanged => 3,
        ChangeKind::Added => 2,
        ChangeKind::Untracked => 1,
    }
}

fn change_status_color(kind: ChangeKind, colors: ThemeColor) -> Hsla {
    match kind {
        ChangeKind::Conflict | ChangeKind::Deleted => colors.danger,
        ChangeKind::Added | ChangeKind::Untracked => colors.success,
        ChangeKind::Modified | ChangeKind::TypeChanged => colors.warning,
    }
}

#[derive(Default)]
pub struct ChangeStatusMaps {
    pub files: HashMap<PathBuf, ChangeKind>,
    pub folders: HashMap<PathBuf, ChangeKind>,
}

pub fn build_change_status_maps(changes: &[FileChange]) -> ChangeStatusMaps {
    let mut files = HashMap::with_capacity(changes.len());
    let mut folders: HashMap<PathBuf, ChangeKind> = HashMap::new();
    for change in changes {
        let Some(kind) = effective_change_kind(change) else {
            continue;
        };
        files.insert(change.path.clone(), kind);
        let mut parent = change.path.parent();
        while let Some(dir) = parent {
            if dir.as_os_str().is_empty() {
                break;
            }
            let entry = folders.entry(dir.to_path_buf()).or_insert(kind);
            if change_status_priority(kind) > change_status_priority(*entry) {
                *entry = kind;
            }
            parent = dir.parent();
        }
    }
    ChangeStatusMaps { files, folders }
}

pub fn render_repo_files(
    props: RepoFilesProps<'_>,
    callbacks: RepoFilesCallbacks,
    cx: &App,
) -> impl IntoElement {
    let colors = cx.theme().colors;
    let total = props.files.len();
    let view = props.view;
    let all_expanded = props.all_expanded;
    let status_maps = props.status_maps;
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
    let on_select_file = callbacks.on_select_file;
    let on_append_open_with = callbacks.on_append_open_with;
    let on_copy_path = callbacks.on_copy_path;
    let tree_state = props.tree;

    div()
        .debug_selector(|| "repo-file-tree-panel".into())
        .size_full()
        .min_h_0()
        .min_w_0()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .border_r_1()
        .border_color(colors.border)
        .flex()
        .flex_col()
        .child(
            div()
                .h_9()
                .flex_shrink_0()
                .px_3()
                .flex()
                .items_center()
                .gap_1()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(rust_i18n::t!("sidebar.repo_files_title").to_string()),
                )
                .child(
                    div()
                        .text_color(colors.muted_foreground)
                        .child(total.to_string()),
                )
                .child(
                    Button::new("repo-files-view-toggle")
                        .icon(Icon::new(view_icon))
                        .small()
                        .ghost()
                        .tooltip(view_label.clone())
                        .accessibility_label(view_label)
                        .on_click(move |_, _, cx| on_set_view(view.toggled(), cx)),
                )
                .child(
                    Button::new("repo-files-expand-toggle")
                        .icon(Icon::new(expansion_icon))
                        .small()
                        .ghost()
                        .disabled(total == 0)
                        .tooltip(expansion_label.clone())
                        .accessibility_label(expansion_label)
                        .on_click(move |_, _, cx| on_set_all_expanded(!all_expanded, cx)),
                )
                .child(
                    Button::new("repo-files-refresh")
                        .when(!props.refreshing, |b| {
                            b.icon(Icon::new(AssetIconName::RefreshCw))
                        })
                        .when(props.refreshing, |b| {
                            b.loading(true)
                                .loading_icon(Icon::new(AssetIconName::RefreshCw))
                        })
                        .small()
                        .ghost()
                        .disabled(props.busy || props.refreshing)
                        .tooltip(rust_i18n::t!("common.refresh").to_string())
                        .accessibility_label(rust_i18n::t!("common.refresh").to_string())
                        .on_click(move |_, _, cx| on_refresh(cx)),
                ),
        )
        .child({
            let options = props.search_options;
            let has_error = props.search_error.is_some();
            let on_toggle_case = callbacks.on_set_search_options.clone();
            let on_toggle_word = callbacks.on_set_search_options.clone();
            let on_toggle_regex = callbacks.on_set_search_options.clone();
            div()
                .flex_shrink_0()
                .px_2()
                .py_1p5()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .child(
                    InputGroup::new("repo-files-search-group")
                        .invalid(has_error)
                        .addon(
                            InputGroupAddon::new("repo-files-search-icon")
                                .align(InputGroupAddonAlignment::InlineStart)
                                .child(
                                    Icon::new(IconName::Search)
                                        .size_3p5()
                                        .text_color(colors.muted_foreground),
                                ),
                        )
                        .input(
                            Input::new(&props.search_input)
                                .cleanable(true)
                                .aria_label(rust_i18n::t!("sidebar.repo_files_search").to_string()),
                        )
                        .addon(
                            InputGroupAddon::new("repo-files-search-options")
                                .align(InputGroupAddonAlignment::InlineEnd)
                                .gap_0p5()
                                .child(
                                    InputGroupButton::new("repo-files-search-case")
                                        .label("Aa")
                                        .px_1p5()
                                        .when(options.case_sensitive, |b| b.secondary())
                                        .when(!options.case_sensitive, |b| b.ghost())
                                        .selected(options.case_sensitive)
                                        .tooltip(
                                            rust_i18n::t!("diff.search_match_case").to_string(),
                                        )
                                        .on_click(move |_, _, cx| {
                                            let mut next = options;
                                            next.case_sensitive = !next.case_sensitive;
                                            on_toggle_case(next, cx);
                                        }),
                                )
                                .child(
                                    InputGroupButton::new("repo-files-search-word")
                                        .label("ab")
                                        .px_1p5()
                                        .when(options.whole_word, |b| b.secondary())
                                        .when(!options.whole_word, |b| b.ghost())
                                        .selected(options.whole_word)
                                        .tooltip(
                                            rust_i18n::t!("diff.search_whole_word").to_string(),
                                        )
                                        .on_click(move |_, _, cx| {
                                            let mut next = options;
                                            next.whole_word = !next.whole_word;
                                            on_toggle_word(next, cx);
                                        }),
                                )
                                .child(
                                    InputGroupButton::new("repo-files-search-regex")
                                        .label(".*")
                                        .px_1p5()
                                        .when(options.regex, |b| b.secondary())
                                        .when(!options.regex, |b| b.ghost())
                                        .selected(options.regex)
                                        .tooltip(props.search_error.map_or_else(
                                            || rust_i18n::t!("diff.search_regex").to_string(),
                                            ToOwned::to_owned,
                                        ))
                                        .on_click(move |_, _, cx| {
                                            let mut next = options;
                                            next.regex = !next.regex;
                                            on_toggle_regex(next, cx);
                                        }),
                                ),
                        ),
                )
        })
        .child(if total == 0 {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .px_3()
                .text_color(colors.muted_foreground)
                .child(rust_i18n::t!("sidebar.repo_files_empty").to_string())
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(
                    Tree::new(&tree_state.clone(), move |_, entry, _, window, cx| {
                        let item = entry.item();
                        let id = item.id.clone();
                        let is_folder = entry.is_folder();
                        let colors = cx.theme().colors;
                        let depth = entry.depth();
                        let padding =
                            gpui_kit::rems(0.5 + 0.75 * depth as f32).to_pixels(window.rem_size());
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
                        let file_path = file_path_from_tree_id(&id).filter(|_| !is_folder);
                        let folder_path =
                            is_folder.then(|| folder_path_from_tree_id(&id)).flatten();
                        let file_status = file_path
                            .as_ref()
                            .and_then(|path| status_maps.files.get(path).copied());
                        let folder_status = folder_path
                            .as_ref()
                            .and_then(|path| status_maps.folders.get(path).copied());

                        let is_dark = cx.theme().is_dark();
                        let icon_path = if is_folder {
                            folder_path.as_deref()
                        } else {
                            file_path.as_deref()
                        };
                        let type_icon = render_tree_item_icon(
                            icon_path,
                            is_folder,
                            entry.is_expanded(),
                            colors,
                            is_dark,
                            cx,
                        );

                        let label_color = file_status
                            .or(folder_status)
                            .map(|kind| change_status_color(kind, colors))
                            .unwrap_or(colors.foreground);

                        let mut contents = div()
                            .flex()
                            .flex_row()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_1p5()
                            .child(disclosure)
                            .child(type_icon)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(label_color)
                                    .child(item.label.clone()),
                            );
                        if let Some(kind) = file_status {
                            let letter = change_status_letter(kind);
                            let status_id = file_path
                                .as_ref()
                                .map(|path| format!("repo-file-status:{}", path.display()))
                                .unwrap_or_default();
                            contents = contents.child(
                                div()
                                    .debug_selector(move || status_id.clone())
                                    .flex_shrink_0()
                                    .w_4()
                                    .text_right()
                                    .text_color(change_status_color(kind, colors))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .child(letter),
                            );
                        } else if let Some(kind) = folder_status {
                            contents = contents.child(
                                div()
                                    .flex_shrink_0()
                                    .w_4()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .child(
                                        div()
                                            .size_1p5()
                                            .rounded_full()
                                            .bg(change_status_color(kind, colors)),
                                    ),
                            );
                        }

                        ListItem::new(id.clone())
                            .accessibility_label(item.label.to_string())
                            .pl(padding)
                            .pr_2()
                            .when(file_path.is_some(), |row| {
                                let on_select = on_select_file.clone();
                                let tree = tree_state.clone();
                                let selection_id = id.clone();
                                let path = file_path.clone().expect("file row has a path");
                                row.on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    tree.update(cx, |tree, cx| {
                                        if let Some(index) = tree.index_of(&selection_id) {
                                            tree.set_selected_index(Some(index), cx);
                                        }
                                    });
                                    on_select(path.clone(), cx);
                                })
                            })
                            .child(contents)
                    })
                    .context_menu({
                        let on_open_with = on_append_open_with.clone();
                        let on_copy = on_copy_path.clone();
                        move |_, entry, menu, window, cx| {
                            let id = &entry.item().id;
                            let target_path = if entry.is_folder() {
                                folder_path_from_tree_id(id)
                            } else {
                                file_path_from_tree_id(id)
                            };
                            let Some(menu_path) = target_path else {
                                return menu;
                            };
                            on_open_with(menu, menu_path.clone(), window, cx)
                                .separator()
                                .item(
                                    PopupMenuItem::new(
                                        rust_i18n::t!("files.copy_path").to_string(),
                                    )
                                    .on_click({
                                        let on_copy = on_copy.clone();
                                        let path = menu_path.clone();
                                        move |_, _, cx| on_copy(path.clone(), cx)
                                    }),
                                )
                        }
                    })
                    .size_full(),
                )
                .into_any_element()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn change(path: &str, staged: Option<ChangeKind>, unstaged: Option<ChangeKind>) -> FileChange {
        FileChange {
            path: PathBuf::from(path),
            old_path: None,
            staged,
            unstaged,
        }
    }

    #[test]
    fn effective_change_kind_prefers_conflict_then_unstaged_then_staged() {
        assert_eq!(
            effective_change_kind(&change(
                "a.rs",
                Some(ChangeKind::Added),
                Some(ChangeKind::Conflict)
            )),
            Some(ChangeKind::Conflict)
        );
        assert_eq!(
            effective_change_kind(&change(
                "a.rs",
                Some(ChangeKind::Added),
                Some(ChangeKind::Modified)
            )),
            Some(ChangeKind::Modified)
        );
        assert_eq!(
            effective_change_kind(&change("a.rs", Some(ChangeKind::Added), None)),
            Some(ChangeKind::Added)
        );
        assert_eq!(
            effective_change_kind(&change("a.rs", None, Some(ChangeKind::Untracked))),
            Some(ChangeKind::Untracked)
        );
    }

    #[test]
    fn status_maps_propagate_highest_priority_to_ancestor_folders() {
        let maps = build_change_status_maps(&[
            change("src/ui/button.rs", None, Some(ChangeKind::Untracked)),
            change("src/ui/panel.rs", None, Some(ChangeKind::Modified)),
        ]);
        assert_eq!(
            maps.files.get(Path::new("src/ui/button.rs")),
            Some(&ChangeKind::Untracked)
        );
        assert_eq!(
            maps.folders.get(Path::new("src/ui")),
            Some(&ChangeKind::Modified)
        );
        assert_eq!(
            maps.folders.get(Path::new("src")),
            Some(&ChangeKind::Modified)
        );
    }

    #[test]
    fn change_status_letters_match_vscode_conventions() {
        assert_eq!(change_status_letter(ChangeKind::Modified), "M");
        assert_eq!(change_status_letter(ChangeKind::Untracked), "U");
        assert_eq!(change_status_letter(ChangeKind::Added), "A");
        assert_eq!(change_status_letter(ChangeKind::Deleted), "D");
        assert_eq!(change_status_letter(ChangeKind::Conflict), "!");
    }
}

//! Generic reusable GPUI file-tree panel with Tree↔List toggle, expand/collapse
//! all, language icons, and optional metadata slots (`+N/-M`, viewed check,
//! status badge, secondary tags). Built-in i18n with optional label overrides;
//! zero Git dependencies.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tree::{Tree, TreeState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, SharedString, div};

use crate::language_icons::file_icon_for_path;
use crate::tree_builder::{
    FileTreeView, file_path_from_tree_id, folder_path_from_tree_id, normalize_tree_path_id,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileTreeTone {
    #[default]
    Default,
    Muted,
    Primary,
    Success,
    Warning,
    Danger,
}

impl FileTreeTone {
    pub fn color(self, colors: ThemeColor) -> Hsla {
        match self {
            Self::Default => colors.foreground,
            Self::Muted => colors.muted_foreground,
            Self::Primary => colors.primary,
            Self::Success => colors.success,
            Self::Warning => colors.warning,
            Self::Danger => colors.danger,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTreeRowMeta {
    pub path: PathBuf,
    pub display_label: Option<String>,
    pub additions: Option<u32>,
    pub deletions: Option<u32>,
    pub checked: bool,
    pub status_badge: Option<(SharedString, FileTreeTone)>,
    pub secondary_tags: Vec<(SharedString, FileTreeTone)>,
}

impl FileTreeRowMeta {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            display_label: None,
            additions: None,
            deletions: None,
            checked: false,
            status_badge: None,
            secondary_tags: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct FileTreeLabels {
    pub title: SharedString,
    pub tree_view_tooltip: SharedString,
    pub list_view_tooltip: SharedString,
    pub expand_all_tooltip: SharedString,
    pub collapse_all_tooltip: SharedString,
    pub empty_label: SharedString,
}

impl Default for FileTreeLabels {
    fn default() -> Self {
        Self {
            title: crate::t!("files.title").to_string().into(),
            tree_view_tooltip: crate::t!("files.tree_view").to_string().into(),
            list_view_tooltip: crate::t!("files.list_view").to_string().into(),
            expand_all_tooltip: crate::t!("files.expand_all").to_string().into(),
            collapse_all_tooltip: crate::t!("files.collapse_all").to_string().into(),
            empty_label: crate::t!("files.empty").to_string().into(),
        }
    }
}

impl FileTreeLabels {
    pub fn title(mut self, label: impl Into<SharedString>) -> Self {
        self.title = label.into();
        self
    }

    pub fn tree_view_tooltip(mut self, label: impl Into<SharedString>) -> Self {
        self.tree_view_tooltip = label.into();
        self
    }

    pub fn list_view_tooltip(mut self, label: impl Into<SharedString>) -> Self {
        self.list_view_tooltip = label.into();
        self
    }

    pub fn expand_all_tooltip(mut self, label: impl Into<SharedString>) -> Self {
        self.expand_all_tooltip = label.into();
        self
    }

    pub fn collapse_all_tooltip(mut self, label: impl Into<SharedString>) -> Self {
        self.collapse_all_tooltip = label.into();
        self
    }

    pub fn empty_label(mut self, label: impl Into<SharedString>) -> Self {
        self.empty_label = label.into();
        self
    }
}

pub type FileIconRenderFn =
    Rc<dyn Fn(Option<&Path>, bool, bool, ThemeColor, bool, &App) -> AnyElement>;
pub type FileTreeSelectCallback = Rc<dyn Fn(PathBuf, &mut App)>;
pub type FileTreeViewToggleCallback = Rc<dyn Fn(FileTreeView, &mut App)>;
pub type FileTreeExpandCallback = Rc<dyn Fn(bool, &mut App)>;

pub struct GenericFileTreeProps<'a> {
    pub tree: Entity<TreeState>,
    pub entries: &'a [FileTreeRowMeta],
    pub view: FileTreeView,
    pub all_expanded: bool,
    pub selected_path: Option<&'a Path>,
    pub labels: FileTreeLabels,
    pub show_header: bool,
    pub extra_header_actions: Vec<AnyElement>,
}

pub struct GenericFileTreeCallbacks {
    pub on_select_path: FileTreeSelectCallback,
    pub on_set_view: FileTreeViewToggleCallback,
    pub on_set_all_expanded: FileTreeExpandCallback,
    pub icon_renderer: Option<FileIconRenderFn>,
}

fn default_icon(
    path: Option<&Path>,
    is_folder: bool,
    is_expanded: bool,
    colors: ThemeColor,
) -> AnyElement {
    if is_folder {
        Icon::new(if is_expanded {
            IconName::FolderOpen
        } else {
            IconName::FolderClosed
        })
        .size_4()
        .text_color(colors.muted_foreground)
        .into_any_element()
    } else if let Some(p) = path {
        let spec = file_icon_for_path(p);
        Icon::new(spec.icon)
            .size_4()
            .text_color(spec.accent.color(colors))
            .into_any_element()
    } else {
        Icon::new(IconName::File)
            .size_4()
            .text_color(colors.muted_foreground)
            .into_any_element()
    }
}

pub fn render_generic_file_tree(
    props: GenericFileTreeProps<'_>,
    callbacks: GenericFileTreeCallbacks,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let total = props.entries.len();
    let view = props.view;
    let all_expanded = props.all_expanded;
    let selected_normalized = props.selected_path.map(normalize_tree_path_id);
    let meta_by_path: HashMap<String, FileTreeRowMeta> = props
        .entries
        .iter()
        .filter(|entry| {
            entry.display_label.is_some()
                || entry.additions.is_some()
                || entry.deletions.is_some()
                || entry.checked
                || entry.status_badge.is_some()
                || !entry.secondary_tags.is_empty()
        })
        .map(|entry| (normalize_tree_path_id(&entry.path), entry.clone()))
        .collect();
    let meta_rc = Rc::new(meta_by_path);

    let (view_icon, view_label) = match view {
        FileTreeView::Tree => (AssetIconName::FolderTree, props.labels.list_view_tooltip),
        FileTreeView::List => (AssetIconName::List, props.labels.tree_view_tooltip),
    };
    let (expand_icon, expand_label) = if all_expanded {
        (AssetIconName::ChevronsUp, props.labels.collapse_all_tooltip)
    } else {
        (AssetIconName::ChevronsDown, props.labels.expand_all_tooltip)
    };
    let on_set_view = callbacks.on_set_view;
    let on_set_all_expanded = callbacks.on_set_all_expanded;
    let on_select_path = callbacks.on_select_path;
    let icon_renderer = callbacks.icon_renderer;
    let tree_state = props.tree;

    let header = props.show_header.then(|| {
        div()
            .h_9()
            .flex_shrink_0()
            .px_2p5()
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
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(colors.muted_foreground)
                    .child(format!("{} ({total})", props.labels.title)),
            )
            .children(props.extra_header_actions)
            .child(
                Button::new("generic-file-tree-view-toggle")
                    .debug_selector(|| "generic-file-tree-view-toggle".into())
                    .icon(Icon::new(view_icon).size_3p5())
                    .xsmall()
                    .ghost()
                    .tooltip(view_label.clone())
                    .accessibility_label(view_label)
                    .on_click(move |_, _, cx| on_set_view(view.toggled(), cx)),
            )
            .child(
                Button::new("generic-file-tree-expand-toggle")
                    .debug_selector(|| "generic-file-tree-expand-toggle".into())
                    .icon(Icon::new(expand_icon).size_3p5())
                    .xsmall()
                    .ghost()
                    .disabled(total == 0 || view == FileTreeView::List)
                    .tooltip(expand_label.clone())
                    .accessibility_label(expand_label)
                    .on_click(move |_, _, cx| on_set_all_expanded(!all_expanded, cx)),
            )
    });

    let body = if total == 0 {
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .px_3()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(props.labels.empty_label)
            .into_any_element()
    } else {
        let mono_font = cx.theme().mono_font_family.clone();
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
                        gpui_kit::rems(0.4 + 0.65 * depth as f32).to_pixels(window.rem_size());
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
                    let folder_path = is_folder.then(|| folder_path_from_tree_id(&id)).flatten();
                    let normalized = file_path.as_deref().map(normalize_tree_path_id);
                    let meta = normalized.as_deref().and_then(|k| meta_rc.get(k));
                    let is_selected = normalized
                        .as_deref()
                        .is_some_and(|k| selected_normalized.as_deref() == Some(k));
                    let is_dark = cx.theme().is_dark();
                    let icon_path = if is_folder {
                        folder_path.as_deref()
                    } else {
                        file_path.as_deref()
                    };
                    let icon_el = if meta.is_some_and(|m| m.checked) {
                        Icon::new(AssetIconName::Check)
                            .size_4()
                            .text_color(colors.success)
                            .into_any_element()
                    } else if let Some(renderer) = icon_renderer.as_ref() {
                        renderer(
                            icon_path,
                            is_folder,
                            entry.is_expanded(),
                            colors,
                            is_dark,
                            cx,
                        )
                    } else {
                        default_icon(icon_path, is_folder, entry.is_expanded(), colors)
                    };

                    let mut row_content = div()
                        .flex()
                        .flex_row()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .child(disclosure)
                        .child(icon_el)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(if is_folder {
                                    colors.muted_foreground
                                } else {
                                    colors.foreground
                                })
                                .child(
                                    meta.and_then(|m| m.display_label.clone())
                                        .map(SharedString::from)
                                        .unwrap_or_else(|| item.label.clone()),
                                ),
                        );

                    if let Some(meta) = meta {
                        if let Some(add) = meta.additions {
                            row_content = row_content.child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .font_family(mono_font.clone())
                                    .text_color(colors.success)
                                    .child(format!("+{add}")),
                            );
                        }
                        if let Some(del) = meta.deletions {
                            row_content = row_content.child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .font_family(mono_font.clone())
                                    .text_color(colors.danger)
                                    .child(format!("-{del}")),
                            );
                        }
                        for (tag, tone) in &meta.secondary_tags {
                            row_content = row_content.child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .font_family(mono_font.clone())
                                    .text_color(tone.color(colors))
                                    .child(tag.clone()),
                            );
                        }
                        if let Some((badge, tone)) = &meta.status_badge {
                            row_content = row_content.child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(tone.color(colors))
                                    .child(badge.clone()),
                            );
                        }
                    }

                    ListItem::new(id.clone())
                        .accessibility_label(item.label.to_string())
                        .h_8()
                        .pl(padding)
                        .pr_2()
                        .selected(is_selected)
                        .when_some(file_path, |row, path| {
                            let on_select = on_select_path.clone();
                            let tree = tree_state.clone();
                            let selection_id = id.clone();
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
                        .child(row_content)
                })
                .size_full(),
            )
            .into_any_element()
    };

    div()
        .size_full()
        .min_h_0()
        .min_w_0()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .flex()
        .flex_col()
        .children(header)
        .child(body)
        .into_any_element()
}

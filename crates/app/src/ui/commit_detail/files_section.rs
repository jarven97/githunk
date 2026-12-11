use super::*;

pub(super) struct CommitFilesSection<'a> {
    pub(super) tree: Entity<TreeState>,
    pub(super) files: &'a [githunk_git_core::FileChange],
    pub(super) loading: bool,
    pub(super) view: FileTreeView,
    pub(super) all_expanded: bool,
    pub(super) collapsed: bool,
    pub(super) on_toggle_collapsed: CommitActionCallback,
    pub(super) on_set_view: CommitFileTreeViewCallback,
    pub(super) on_set_all_expanded: CommitBoolCallback,
}

pub(super) fn file_tree_section(
    section: CommitFilesSection<'_>,
    colors: ThemeColor,
    on_file_click: CommitPathCallback,
) -> AnyElement {
    let CommitFilesSection {
        tree,
        files,
        loading,
        view,
        all_expanded,
        collapsed,
        on_toggle_collapsed,
        on_set_view,
        on_set_all_expanded,
    } = section;
    let statuses: HashMap<PathBuf, ChangeKind> = files
        .iter()
        .map(|file| {
            (
                file.path.clone(),
                file.staged
                    .or(file.unstaged)
                    .unwrap_or(ChangeKind::Modified),
            )
        })
        .collect();
    let (view_icon, view_label) = match view {
        FileTreeView::Tree => (
            AssetIconName::FolderTree,
            crate::t!("files.list_view").to_string(),
        ),
        FileTreeView::List => (
            AssetIconName::List,
            crate::t!("files.tree_view").to_string(),
        ),
    };
    let (expansion_icon, expansion_label) = if all_expanded {
        (
            AssetIconName::ChevronsUp,
            crate::t!("files.collapse_all").to_string(),
        )
    } else {
        (
            AssetIconName::ChevronsDown,
            crate::t!("files.expand_all").to_string(),
        )
    };
    let next_view = view.toggled();

    let header = div()
        .id("commit-files-header")
        .debug_selector(|| "commit-files-header".into())
        .py_1p5()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .hover(|style| style.bg(colors.list_hover.opacity(0.4)))
        .on_click(move |_, _, cx| on_toggle_collapsed(cx))
        .when(!collapsed, |el| {
            el.border_b_1().border_color(colors.sidebar_border)
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    Icon::new(if collapsed {
                        AssetIconName::ChevronRight
                    } else {
                        AssetIconName::ChevronDown
                    })
                    .size_3p5()
                    .flex_shrink_0()
                    .text_color(colors.muted_foreground),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(crate::t!("commit_detail.changed_files").to_string()),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .text_color(colors.muted_foreground)
                        .child(files.len().to_string()),
                )
                .when(!collapsed, |actions| {
                    actions
                        .child(
                            Button::new("toggle-commit-files-view")
                                .icon(Icon::new(view_icon))
                                .ghost()
                                .accessibility_label(view_label.clone())
                                .tooltip(view_label)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    on_set_view(next_view, cx);
                                }),
                        )
                        .child(
                            Button::new("toggle-all-commit-file-items")
                                .icon(Icon::new(expansion_icon))
                                .ghost()
                                .disabled(files.is_empty())
                                .accessibility_label(expansion_label.clone())
                                .tooltip(expansion_label)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    on_set_all_expanded(!all_expanded, cx);
                                }),
                        )
                }),
        );

    if collapsed {
        return div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .child(header)
            .into_any_element();
    }

    div()
        .w_full()
        .flex_1()
        .min_h(px(180.0))
        .min_w_0()
        .flex()
        .flex_col()
        .child(header)
        .child(if loading && files.is_empty() {
            centered_message(&crate::t!("commit_detail.loading_files"), colors)
        } else if files.is_empty() {
            centered_message(&crate::t!("commit_detail.no_changed_files"), colors)
        } else {
            div()
                .flex_1()
                .min_h(px(140.0))
                .min_w_0()
                .child(Tree::new(&tree.clone(), {
                    let on_file_click = on_file_click.clone();
                    move |_, entry, _, window, cx| {
                        let item = entry.item();
                        let id = item.id.clone();
                        let label = item.label.clone();
                        let is_folder = entry.is_folder();
                        let path = (!is_folder)
                            .then(|| githunk_file_tree::path_from_file_tree_id(&id))
                            .flatten();
                        let preview_path = path.clone();
                        let on_file_click = on_file_click.clone();
                        let selection_tree = tree.clone();
                        let selection_id = id.clone();
                        let colors = cx.theme().colors;
                        let icon_color = if is_folder {
                            colors.muted_foreground
                        } else {
                            colors.foreground
                        };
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
                        let type_icon = if is_folder {
                            Icon::new(if entry.is_expanded() {
                                IconName::FolderOpen
                            } else {
                                IconName::FolderClosed
                            })
                            .size_4()
                            .text_color(icon_color)
                            .into_any_element()
                        } else if let Some(path) = &path {
                            let spec = githunk_file_tree::file_icon_for_path(path);
                            Icon::new(spec.icon)
                                .size_4()
                                .text_color(spec.accent.color(colors))
                                .into_any_element()
                        } else {
                            Icon::new(IconName::File)
                                .size_4()
                                .text_color(icon_color)
                                .into_any_element()
                        };
                        let mut contents = div()
                            .flex()
                            .flex_row()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_1()
                            .child(disclosure)
                            .child(type_icon)
                            .child(div().flex_1().min_w_0().truncate().child(label));
                        if let Some(path) = path
                            && let Some(kind) = statuses.get(&path)
                        {
                            contents = contents.child(
                                div()
                                    .w_4()
                                    .flex_shrink_0()
                                    .text_right()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(status_color(*kind, colors))
                                    .child(status_label(*kind)),
                            );
                        }
                        ListItem::new(id)
                            .accessibility_label(item.label.clone())
                            .h_8()
                            .pl(gpui_kit::rems(0.5 * (entry.depth() + 1) as f32)
                                .to_pixels(window.rem_size()))
                            .pr_2()
                            .when(preview_path.is_some(), |item| {
                                item.on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    selection_tree.update(cx, |tree, cx| {
                                        if let Some(index) = tree.index_of(&selection_id) {
                                            tree.set_selected_index(Some(index), cx);
                                        }
                                    });
                                    if let Some(path) = preview_path.clone() {
                                        on_file_click(path, window, cx);
                                    }
                                })
                            })
                            .child(contents)
                    }
                }))
                .size_full()
                .into_any_element()
        })
        .into_any_element()
}

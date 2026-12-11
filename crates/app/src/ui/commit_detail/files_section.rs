use super::*;

pub(super) struct CommitFilesSection<'a> {
    pub(super) app: &'a Entity<GitHunk>,
    pub(super) tree: Entity<TreeState>,
    pub(super) files: &'a [git_core::FileChange],
    pub(super) loading: bool,
    pub(super) view: crate::ui::file_tree::FileTreeView,
    pub(super) all_expanded: bool,
}

pub(super) fn file_tree_section(
    section: CommitFilesSection<'_>,
    colors: ThemeColor,
    on_file_click: impl Fn(PathBuf, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    let CommitFilesSection {
        app,
        tree,
        files,
        loading,
        view,
        all_expanded,
    } = section;
    let on_file_click = Rc::new(on_file_click);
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
        crate::ui::file_tree::FileTreeView::Tree => (
            AssetIconName::FolderTree,
            crate::t!("files.list_view").to_string(),
        ),
        crate::ui::file_tree::FileTreeView::List => (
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
    let view_app = app.clone();
    let expansion_app = app.clone();

    div()
        .size_full()
        .min_h_0()
        .min_w_0()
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
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(crate::t!("commit_detail.changed_files").to_string()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(files.len().to_string()),
                        )
                        .child(
                            Button::new("toggle-commit-files-view")
                                .icon(Icon::new(view_icon))
                                .xsmall()
                                .ghost()
                                .accessibility_label(view_label.clone())
                                .tooltip(view_label)
                                .on_click(move |_, _, cx| {
                                    view_app.update(cx, |app, cx| {
                                        app.set_commit_file_tree_view(next_view, cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("toggle-all-commit-file-items")
                                .icon(Icon::new(expansion_icon))
                                .xsmall()
                                .ghost()
                                .disabled(files.is_empty())
                                .accessibility_label(expansion_label.clone())
                                .tooltip(expansion_label)
                                .on_click(move |_, _, cx| {
                                    expansion_app.update(cx, |app, cx| {
                                        app.set_all_commit_file_items_expanded(!all_expanded, cx);
                                    });
                                }),
                        ),
                ),
        )
        .child(if loading && files.is_empty() {
            centered_message(&crate::t!("commit_detail.loading_files"), colors)
        } else if files.is_empty() {
            centered_message(&crate::t!("commit_detail.no_changed_files"), colors)
        } else {
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(Tree::new(&tree.clone(), {
                    let on_file_click = on_file_click.clone();
                    move |_, entry, _, window, cx| {
                        let item = entry.item();
                        let id = item.id.clone();
                        let label = item.label.clone();
                        let is_folder = entry.is_folder();
                        let path = (!is_folder)
                            .then(|| crate::ui::file_tree::path_from_file_tree_id(&id))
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
                            .child(div().flex_1().min_w_0().truncate().text_xs().child(label));
                        if let Some(path) = path
                            && let Some(kind) = statuses.get(&path)
                        {
                            contents = contents.child(
                                div()
                                    .w_4()
                                    .flex_shrink_0()
                                    .text_right()
                                    .text_xs()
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

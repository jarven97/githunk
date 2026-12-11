use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use git_core::{ChangeKind, CommitInfo, CommitPair};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tree::{Tree, TreeState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Entity, div};

use crate::GitHunk;
use crate::state::Comparison;

pub fn render(
    app: &mut GitHunk,
    cx: &mut gpui_kit::Context<GitHunk>,
    window: &mut gpui_kit::Window,
) -> impl IntoElement {
    let Some(tab) = app.active_tab() else {
        return div();
    };
    let target = tab.read(cx).comparison_target();
    let pair = target.and_then(|target| match target {
        Comparison::Commits(pair) => Some(pair),
        Comparison::Worktree { .. } => None,
    });
    let anchor = target
        .and_then(|target| match target {
            Comparison::Commits(_) => tab.read(cx).selected_commits().first().copied(),
            Comparison::Worktree { oid } => Some(oid),
        })
        .or_else(|| tab.read(cx).selected_commits().first().copied());
    let selected = tab.read(cx).selected_commit();
    let commit = tab
        .read(cx)
        .history()
        .and_then(|history| {
            selected
                .and_then(|selected| history.commits.iter().find(|commit| commit.oid == selected))
        })
        .cloned();
    let colors = cx.theme().colors;
    let title = if matches!(target, Some(Comparison::Worktree { .. })) {
        crate::t!("commit_detail.worktree_comparison").to_string()
    } else if pair.is_some() {
        crate::t!("commit_detail.two_selected").to_string()
    } else if anchor.is_some() {
        crate::t!("commit_detail.one_selected").to_string()
    } else {
        crate::t!("commit_detail.title").to_string()
    };

    let content: AnyElement = if target.is_some() || anchor.is_some() {
        render_comparison(app, &tab, target, pair, anchor, cx, window)
    } else if let Some(commit) = commit {
        render_single_commit(app, &tab, commit, cx)
    } else {
        empty_state(colors)
    };

    div()
        .size_full()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .flex()
        .flex_col()
        .child(
            div()
                .h_11()
                .flex_shrink_0()
                .px_3()
                .flex()
                .items_center()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .child(
                    div()
                        .debug_selector(|| "commit-detail-title".into())
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(title),
                ),
        )
        .child(content)
}

fn render_single_commit(
    app: &mut GitHunk,
    tab: &gpui_kit::Entity<crate::state::RepoTab>,
    commit: CommitInfo,
    cx: &mut gpui_kit::Context<GitHunk>,
) -> AnyElement {
    let oid = commit.oid;
    let tab_state = tab.read(cx);
    let files = tab_state.commit_files(oid).unwrap_or_default();
    let loading = tab_state.commit_files_loading(oid);
    let colors = cx.theme().colors;
    let tree = app.commit_file_tree.clone();
    let app_entity = cx.entity();
    let view = app.commit_file_tree_view;
    let all_expanded = crate::ui::commit_items_all_expanded(files, &app.expanded_tree_items);

    div()
        .size_full()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .flex_shrink_0()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .child(commit_card(None, &commit, colors.info, colors)),
        )
        .child(file_tree_section(
            CommitFilesSection {
                app: &app_entity,
                tree: tree.clone(),
                files,
                loading,
                view,
                all_expanded,
            },
            colors,
            cx.processor(|app, path: PathBuf, _, cx| app.select_commit_path(path, cx)),
        ))
        .into_any_element()
}

fn render_comparison(
    app: &mut GitHunk,
    tab: &gpui_kit::Entity<crate::state::RepoTab>,
    target: Option<Comparison>,
    pair: Option<CommitPair>,
    anchor: Option<[u8; 20]>,
    cx: &mut gpui_kit::Context<GitHunk>,
    _window: &mut gpui_kit::Window,
) -> AnyElement {
    let colors = cx.theme().colors;
    let history = tab.read(cx).history().cloned();
    let find_commit = |oid: [u8; 20]| {
        history
            .as_ref()
            .and_then(|history| history.commits.iter().find(|commit| commit.oid == oid))
            .cloned()
    };
    let files_tree = {
        let view = app.commit_file_tree_view;
        let tab_state = tab.read(cx);
        let files = target
            .and_then(|target| tab_state.comparison_files(target))
            .unwrap_or_default();
        let loading = target.is_some_and(|target| tab_state.comparison_files_loading(target));
        let tree = app.comparison_file_tree.clone();
        let all_expanded = crate::ui::commit_items_all_expanded(files, &app.expanded_tree_items);
        let app_entity = cx.entity();
        file_tree_section(
            CommitFilesSection {
                app: &app_entity,
                tree: tree.clone(),
                files,
                loading,
                view,
                all_expanded,
            },
            colors,
            cx.processor(|app, path: PathBuf, _, cx| app.select_comparison_path(path, cx)),
        )
    };

    let base_commit = target.and_then(|target| match target {
        Comparison::Commits(pair) => find_commit(pair.base),
        Comparison::Worktree { oid } => find_commit(oid),
    });
    let target_commit = pair.and_then(|pair| find_commit(pair.target));
    let cards = if let (Some(_pair), Some(base), Some(target)) =
        (pair, base_commit.clone(), target_commit.clone())
    {
        div()
            .flex_shrink_0()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .child(commit_card(Some("A"), &base, colors.info, colors))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(format!("{} → {}", base.short_oid(), target.short_oid())),
                    )
                    .child(
                        Button::new("swap-comparison")
                            .icon(Icon::new(AssetIconName::ArrowLeftRight))
                            .small()
                            .ghost()
                            .accessibility_label(
                                crate::t!("commit_detail.swap_comparison").to_string(),
                            )
                            .tooltip(crate::t!("commit_detail.swap_comparison").to_string())
                            .on_click(cx.listener(|app, _: &gpui_kit::ClickEvent, _, cx| {
                                app.swap_comparison(cx)
                            })),
                    ),
            )
            .child(commit_card(Some("B"), &target, colors.success, colors))
            .into_any_element()
    } else if let Some(commit) =
        base_commit.filter(|_| matches!(target, Some(Comparison::Worktree { .. })))
    {
        div()
            .flex_shrink_0()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .child(commit_card(Some("A"), &commit, colors.info, colors))
            .child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(format!(
                        "{} → {}",
                        commit.short_oid(),
                        crate::t!("commit_detail.working_tree")
                    )),
            )
            .child(working_tree_card(colors.success, colors))
            .into_any_element()
    } else if let Some(commit) = anchor.and_then(find_commit) {
        div()
            .flex_shrink_0()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .child(commit_card(Some("A"), &commit, colors.info, colors))
            .child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(crate::t!("commit_detail.select_another").to_string()),
            )
            .into_any_element()
    } else {
        div().into_any_element()
    };

    div()
        .size_full()
        .min_h_0()
        .flex()
        .flex_col()
        .child(cards)
        .child(files_tree)
        .into_any_element()
}

fn working_tree_card(accent: gpui_kit::Hsla, colors: ThemeColor) -> AnyElement {
    div()
        .flex_shrink_0()
        .p_2()
        .flex()
        .items_center()
        .gap_2()
        .rounded_md()
        .border_1()
        .border_color(colors.sidebar_border)
        .child(
            div()
                .w_5()
                .h_5()
                .rounded_sm()
                .bg(accent.opacity(0.18))
                .text_color(accent)
                .text_xs()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .flex()
                .items_center()
                .justify_center()
                .child("B"),
        )
        .child(
            div()
                .text_xs()
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .child(crate::t!("commit_detail.working_tree").to_string()),
        )
        .into_any_element()
}

fn commit_card(
    label: Option<&str>,
    commit: &CommitInfo,
    accent: gpui_kit::Hsla,
    colors: ThemeColor,
) -> AnyElement {
    let selector = match label {
        Some("A") => "commit-card-a",
        Some("B") => "commit-card-b",
        _ => "commit-card",
    };
    let meta = crate::t!(
        "commit_detail.compact_meta",
        date = commit.authored_at.clone(),
        author = commit.author_name.clone()
    )
    .to_string();

    div()
        .debug_selector(move || selector.to_owned())
        .flex_shrink_0()
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
        .rounded_md()
        .border_1()
        .border_color(colors.sidebar_border)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .when_some(label, |row, label| {
                    row.child(
                        div()
                            .w_5()
                            .h_5()
                            .flex_shrink_0()
                            .rounded_sm()
                            .bg(accent.opacity(0.18))
                            .text_color(accent)
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(label.to_owned()),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(commit.subject.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(commit.short_oid()),
                ),
        )
        .when(!commit.refs.is_empty(), |card| {
            card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(commit.refs.iter().map(|reference| {
                        Tag::new()
                            .small()
                            .text_color(colors.info)
                            .child(reference.clone())
                    })),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(meta),
        )
        .into_any_element()
}

struct CommitFilesSection<'a> {
    app: &'a Entity<GitHunk>,
    tree: Entity<TreeState>,
    files: &'a [git_core::FileChange],
    loading: bool,
    view: crate::ui::FileTreeView,
    all_expanded: bool,
}

fn file_tree_section(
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
        crate::ui::FileTreeView::Tree => (
            AssetIconName::FolderTree,
            crate::t!("files.list_view").to_string(),
        ),
        crate::ui::FileTreeView::List => (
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
                            .then(|| crate::ui::path_from_file_tree_id(&id))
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

fn centered_message(message: &str, colors: ThemeColor) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .text_color(colors.muted_foreground)
        .child(message.to_owned())
        .into_any_element()
}

fn empty_state(colors: ThemeColor) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(colors.muted_foreground)
        .child(crate::t!("commit_detail.select_commit").to_string())
        .into_any_element()
}

fn status_label(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Added => "A",
        ChangeKind::Deleted => "D",
        ChangeKind::TypeChanged => "T",
        _ => "M",
    }
}

fn status_color(kind: ChangeKind, colors: ThemeColor) -> gpui_kit::Hsla {
    match kind {
        ChangeKind::Added => colors.success,
        ChangeKind::Deleted => colors.danger,
        ChangeKind::TypeChanged => colors.warning,
        _ => colors.info,
    }
}

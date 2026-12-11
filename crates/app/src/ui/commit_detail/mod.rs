mod comparison;
mod files_section;
mod review_bar;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use githunk_git_core::{ChangeKind, CommitInfo, CommitPair};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::tree::{Tree, TreeState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, Window, div, px};

use crate::state::{Comparison, RepoTab};
use crate::ui::commit_graph::{RefSlotMetadata, build_ref_slot_badges};
use githunk_file_tree::FileTreeView;

pub(crate) type CommitPathCallback = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub(crate) type CommitActionCallback = Rc<dyn Fn(&mut App)>;
pub(crate) type CommitOidCallback = Rc<dyn Fn([u8; 20], &mut App)>;
pub(crate) type CommitFileTreeViewCallback = Rc<dyn Fn(FileTreeView, &mut App)>;
pub(crate) type CommitBoolCallback = Rc<dyn Fn(bool, &mut App)>;

pub(crate) struct CommitDetailProps<'a> {
    pub(crate) tab: Entity<RepoTab>,
    pub(crate) commit_file_tree: Entity<TreeState>,
    pub(crate) comparison_file_tree: Entity<TreeState>,
    pub(crate) file_tree_view: FileTreeView,
    pub(crate) expanded_tree_items: &'a HashSet<SharedString>,
    pub(crate) commit_message_expanded: &'a HashSet<[u8; 20]>,
    pub(crate) files_collapsed: bool,
    pub(crate) review_bar: Option<AnyElement>,
}

pub(crate) struct CommitDetailCallbacks {
    pub(crate) on_select_commit_path: CommitPathCallback,
    pub(crate) on_select_comparison_path: CommitPathCallback,
    pub(crate) on_swap_comparison: CommitActionCallback,
    pub(crate) on_set_file_tree_view: CommitFileTreeViewCallback,
    pub(crate) on_set_all_expanded: CommitBoolCallback,
    pub(crate) on_toggle_commit_message: CommitOidCallback,
    pub(crate) on_toggle_files_collapsed: CommitActionCallback,
    pub(crate) on_close: CommitActionCallback,
}

pub(crate) fn render(
    props: CommitDetailProps<'_>,
    callbacks: CommitDetailCallbacks,
    cx: &App,
) -> impl IntoElement {
    let tab = &props.tab;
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
    let commit = selected
        .and_then(|selected| tab.read(cx).commit_by_oid(selected))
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

    let has_selection = target.is_some() || anchor.is_some() || commit.is_some();
    let content: AnyElement = if target.is_some() || anchor.is_some() {
        render_comparison(&props, &callbacks, target, pair, anchor, cx)
    } else if let Some(commit) = commit {
        render_single_commit(&props, &callbacks, commit, cx)
    } else {
        empty_state(colors)
    };
    let on_close = callbacks.on_close.clone();

    div()
        .size_full()
        .min_h_0()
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
                .justify_between()
                .gap_2()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .child(
                    div()
                        .debug_selector(|| "commit-detail-title".into())
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(title),
                )
                .when(has_selection, |header| {
                    header.child(
                        Button::new("close-commit-detail")
                            .debug_selector(|| "close-commit-detail".into())
                            .ghost()
                            .icon(Icon::new(IconName::Close).size_3p5())
                            .tooltip(crate::t!("commit_detail.close").to_string())
                            .on_click(move |_, _, cx| on_close(cx)),
                    )
                }),
        )
        .child(
            div()
                .id("commit-detail-scroll")
                .debug_selector(|| "commit-detail-scroll".into())
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    div()
                        .w_full()
                        .min_h_full()
                        .flex()
                        .flex_col()
                        .child(content)
                        .children(props.review_bar),
                ),
        )
}

fn render_single_commit(
    props: &CommitDetailProps<'_>,
    callbacks: &CommitDetailCallbacks,
    commit: CommitInfo,
    cx: &App,
) -> AnyElement {
    let oid = commit.oid;
    let tab_state = props.tab.read(cx);
    let ref_metadata = RefSlotMetadata::from_snapshot(tab_state.snapshot.as_ref());
    let files = tab_state.commit_files(oid).unwrap_or_default();
    let loading = tab_state.commit_files_loading(oid);
    let colors = cx.theme().colors;
    let all_expanded =
        githunk_file_tree::commit_items_all_expanded(files, props.expanded_tree_items);
    let message_expanded = props.commit_message_expanded.contains(&oid);

    div()
        .w_full()
        .flex_1()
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
                .child(commit_card(
                    None,
                    &commit,
                    &ref_metadata,
                    message_expanded,
                    callbacks.on_toggle_commit_message.clone(),
                    colors.info,
                    colors,
                )),
        )
        .child(file_tree_section(
            CommitFilesSection {
                tree: props.commit_file_tree.clone(),
                files,
                loading,
                view: props.file_tree_view,
                all_expanded,
                collapsed: props.files_collapsed,
                on_toggle_collapsed: callbacks.on_toggle_files_collapsed.clone(),
                on_set_view: callbacks.on_set_file_tree_view.clone(),
                on_set_all_expanded: callbacks.on_set_all_expanded.clone(),
            },
            colors,
            callbacks.on_select_commit_path.clone(),
        ))
        .when(props.files_collapsed, |col| col.child(div().flex_1()))
        .into_any_element()
}

use comparison::*;
use files_section::*;
pub(crate) use review_bar::*;

fn centered_message(message: &str, colors: ThemeColor) -> AnyElement {
    div()
        .flex_1()
        .min_h(px(80.0))
        .flex()
        .items_center()
        .justify_center()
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

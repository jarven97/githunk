mod comparison;
mod files_section;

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

pub(crate) fn render(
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
    let tree = app.file_tree_diff.commit_file_tree.clone();
    let app_entity = cx.entity();
    let view = app.file_tree_diff.commit_file_tree_view;
    let all_expanded = crate::ui::file_tree::commit_items_all_expanded(
        files,
        &app.file_tree_diff.expanded_tree_items,
    );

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

use comparison::*;
use files_section::*;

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

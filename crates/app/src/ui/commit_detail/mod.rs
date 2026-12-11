mod comparison;
mod files_section;
mod review_bar;

use std::collections::HashMap;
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
use gpui_kit::{AnyElement, App, Entity, Window, div, px};

use crate::state::{Comparison, RepoTab};
use crate::ui::commit_graph::{
    RefSlotMetadata, build_ref_slot_badges, commit_lane_color, commit_owner_badges,
};
use crate::ui::{AccordionPane, AccordionPaneStackState, render_accordion_pane_stack};
use githunk_file_tree::FileTreeView;

pub(crate) type CommitPathCallback = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub(crate) type CommitFilePathCallback = Rc<dyn Fn(PathBuf, &mut App)>;
pub(crate) type CommitActionCallback = Rc<dyn Fn(&mut App)>;
pub(crate) type CommitFileTreeViewCallback = Rc<dyn Fn(FileTreeView, &mut App)>;
pub(crate) type CommitBoolCallback = Rc<dyn Fn(bool, &mut App)>;
pub(crate) type CommitStashActionCallback =
    Rc<dyn Fn(String, crate::ui::sidebar::SidebarStashAction, &mut Window, &mut App)>;

pub(crate) struct CommitDetailProps {
    pub(crate) tab: Entity<RepoTab>,
    pub(crate) commit_file_tree: Entity<TreeState>,
    pub(crate) comparison_file_tree: Entity<TreeState>,
    pub(crate) file_tree_view: FileTreeView,
    pub(crate) file_statuses: std::sync::Arc<HashMap<PathBuf, ChangeKind>>,
    pub(crate) all_expanded: bool,
    pub(crate) commits_collapsed: bool,
    pub(crate) files_collapsed: bool,
    pub(crate) review_collapsed: bool,
    pub(crate) pane_stack: Entity<AccordionPaneStackState>,
    pub(crate) review_pane: Option<(AnyElement, AnyElement)>,
}

pub(crate) struct CommitDetailCallbacks {
    pub(crate) on_select_commit_path: CommitPathCallback,
    pub(crate) on_select_comparison_path: CommitPathCallback,
    pub(crate) on_open_default: CommitFilePathCallback,
    pub(crate) on_show_in_finder: CommitFilePathCallback,
    pub(crate) on_copy_path: CommitFilePathCallback,
    pub(crate) on_swap_comparison: CommitActionCallback,
    pub(crate) on_set_file_tree_view: CommitFileTreeViewCallback,
    pub(crate) on_set_all_expanded: CommitBoolCallback,
    pub(crate) on_toggle_commits_collapsed: CommitActionCallback,
    pub(crate) on_toggle_files_collapsed: CommitActionCallback,
    pub(crate) on_stash_action: CommitStashActionCallback,
    pub(crate) on_close: CommitActionCallback,
}

fn commits_section_header(
    title: String,
    collapsed: bool,
    on_toggle: CommitActionCallback,
    colors: ThemeColor,
) -> AnyElement {
    div()
        .id("commit-summary-section-header")
        .h_9()
        .w_full()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .gap_1p5()
        .bg(colors.sidebar)
        .cursor_pointer()
        .hover(|style| style.bg(colors.list_hover.opacity(0.45)))
        .on_click(move |_, _, cx| on_toggle(cx))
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
                .child(title),
        )
        .into_any_element()
}

pub(crate) fn render(
    props: CommitDetailProps,
    callbacks: CommitDetailCallbacks,
    cx: &App,
) -> impl IntoElement {
    let tab = &props.tab;
    let target = tab.read(cx).comparison_target();
    let pair = target.and_then(|target| match target {
        Comparison::Commits(pair) => Some(pair),
        Comparison::Worktree { .. } => None,
    });
    let selected = tab.read(cx).selected_commit();
    let commit = selected
        .and_then(|selected| tab.read(cx).commit_by_oid(selected))
        .cloned();
    let colors = cx.theme().colors;
    let title = if matches!(target, Some(Comparison::Worktree { .. })) {
        crate::t!("commit_detail.worktree_comparison").to_string()
    } else if pair.is_some() {
        crate::t!("commit_detail.two_selected").to_string()
    } else {
        crate::t!("commit_detail.title").to_string()
    };

    let has_selection = target.is_some() || commit.is_some();
    let panes: Option<Vec<AccordionPane>> = if target.is_some() {
        Some(render_comparison_panes(
            &props,
            &callbacks,
            target,
            pair,
            title.clone(),
            cx,
        ))
    } else {
        commit.map(|commit| render_single_commit_panes(&props, &callbacks, commit, title.clone(), cx))
    };

    let content: AnyElement = match panes {
        Some(mut panes) => {
            if let Some((rev_header, rev_body)) = props.review_pane {
                panes.push(AccordionPane {
                    id: "cd-review",
                    header: rev_header,
                    body: Some(rev_body),
                    expanded: !props.review_collapsed,
                    min_height: 160.0,
                });
            }
            render_accordion_pane_stack("commit-detail-pane-stack", props.pane_stack, panes, cx)
        }
        None => empty_state(colors),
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
        .child(div().flex_1().min_h_0().min_w_0().child(content))
}

fn render_single_commit_panes(
    props: &CommitDetailProps,
    callbacks: &CommitDetailCallbacks,
    commit: CommitInfo,
    commits_title: String,
    cx: &App,
) -> Vec<AccordionPane> {
    let oid = commit.oid;
    let tab_state = props.tab.read(cx);
    let ref_metadata = tab_state.ref_slot_metadata();
    let files = tab_state.commit_files(oid).unwrap_or_default();
    let loading = tab_state.commit_files_loading(oid);
    let busy = tab_state.busy.is_some();
    let stash_ref = tab_state
        .snapshot
        .as_ref()
        .and_then(|s| s.stashes.iter().find(|st| st.oid == oid))
        .map(|st| st.reference.clone());
    let colors = cx.theme().colors;
    let all_expanded = props.all_expanded;

    let commits_header = commits_section_header(
        commits_title,
        props.commits_collapsed,
        callbacks.on_toggle_commits_collapsed.clone(),
        colors,
    );
    let commits_body = div()
        .id("commit-detail-card-scroll")
        .size_full()
        .min_h_0()
        .overflow_y_scroll()
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .child(commit_card(
            None,
            &commit,
            tab_state,
            &ref_metadata,
            colors.info,
            colors,
        ))
        .when_some(stash_ref, |card, reference| {
            let on_apply = callbacks.on_stash_action.clone();
            let on_pop = callbacks.on_stash_action.clone();
            let on_drop = callbacks.on_stash_action.clone();
            let ref_apply = reference.clone();
            let ref_pop = reference.clone();
            let ref_drop = reference;
            card.child(
                div()
                    .debug_selector(|| "stash-detail-actions".into())
                    .pt_1()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("stash-detail-apply")
                            .label(
                                crate::t!("sidebar_menu.apply_stash", reference = "")
                                    .trim()
                                    .to_string(),
                            )
                            .secondary()
                            .compact()
                            .disabled(busy)
                            .on_click(move |_, window, cx| {
                                on_apply(
                                    ref_apply.clone(),
                                    crate::ui::sidebar::SidebarStashAction::Apply,
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new("stash-detail-pop")
                            .label(crate::t!("toolbar.pop").to_string())
                            .primary()
                            .compact()
                            .disabled(busy)
                            .on_click(move |_, window, cx| {
                                on_pop(
                                    ref_pop.clone(),
                                    crate::ui::sidebar::SidebarStashAction::Pop,
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new("stash-detail-drop")
                            .label(crate::t!("sidebar_menu.drop_stash").to_string())
                            .ghost()
                            .compact()
                            .disabled(busy)
                            .on_click(move |_, window, cx| {
                                on_drop(
                                    ref_drop.clone(),
                                    crate::ui::sidebar::SidebarStashAction::Drop,
                                    window,
                                    cx,
                                );
                            }),
                    ),
            )
        })
        .into_any_element();

    let (files_header, files_body) = file_tree_section(
        CommitFilesSection {
            tree: props.commit_file_tree.clone(),
            files,
            statuses: std::sync::Arc::clone(&props.file_statuses),
            loading,
            view: props.file_tree_view,
            all_expanded,
            collapsed: props.files_collapsed,
            on_toggle_collapsed: callbacks.on_toggle_files_collapsed.clone(),
            on_set_view: callbacks.on_set_file_tree_view.clone(),
            on_set_all_expanded: callbacks.on_set_all_expanded.clone(),
            on_open_default: callbacks.on_open_default.clone(),
            on_show_in_finder: callbacks.on_show_in_finder.clone(),
            on_copy_path: callbacks.on_copy_path.clone(),
        },
        colors,
        callbacks.on_select_commit_path.clone(),
    );

    vec![
        AccordionPane {
            id: "cd-commits",
            header: commits_header,
            body: Some(commits_body),
            expanded: !props.commits_collapsed,
            min_height: 140.0,
        },
        AccordionPane {
            id: "cd-files",
            header: files_header,
            body: Some(files_body),
            expanded: !props.files_collapsed,
            min_height: 130.0,
        },
    ]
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

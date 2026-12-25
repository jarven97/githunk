mod comparison;
mod files_section;

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use githunk_core::{ChangeKind, CommitInfo, CommitPair};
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
use crate::ui::{
    AccordionPane, AccordionPaneStackState, collapsible_section_header, render_accordion_pane_stack,
};
use githunk_file_tree::FileTreeView;

pub type CommitPathCallback = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub type CommitFilePathCallback = Rc<dyn Fn(PathBuf, &mut App)>;
pub type CommitOpenWithMenuCallback = Rc<
    dyn Fn(
        gpui_kit::component::menu::PopupMenu,
        PathBuf,
        &mut Window,
        &mut gpui_kit::Context<gpui_kit::component::menu::PopupMenu>,
    ) -> gpui_kit::component::menu::PopupMenu,
>;
pub type CommitActionCallback = Rc<dyn Fn(&mut App)>;
pub type CommitFileTreeViewCallback = Rc<dyn Fn(FileTreeView, &mut App)>;
pub type CommitBoolCallback = Rc<dyn Fn(bool, &mut App)>;
pub type CommitDecorateTextCallback =
    Rc<dyn Fn(&str, &App) -> Vec<githunk_plugin_api::TextDecoration>>;
pub type CommitOpenUrlCallback = Rc<dyn Fn(String, &mut App)>;
pub type CommitBodyDeliverCallback = Box<dyn FnOnce(Option<String>, &mut gpui_kit::AsyncApp)>;
pub type CommitLoadBodyCallback =
    Rc<dyn Fn(githunk_core::RepoContext, [u8; 20], CommitBodyDeliverCallback, &App)>;

#[derive(Clone)]
pub struct CommitAuthorPresentation {
    pub login: Option<String>,
    pub profile_url: Option<String>,
    pub avatar: Option<std::sync::Arc<gpui_kit::RenderImage>>,
}

pub type CommitResolveAuthorCallback =
    Rc<dyn Fn([u8; 20], &str, &str, &App) -> Option<CommitAuthorPresentation>>;
pub type TextDecoratorCallback = CommitDecorateTextCallback;
pub type OpenUrlCallback = CommitOpenUrlCallback;

pub struct CommitDetailProps {
    pub tab: Entity<RepoTab>,
    pub commit_file_tree: Entity<TreeState>,
    pub comparison_file_tree: Entity<TreeState>,
    pub file_tree_view: FileTreeView,
    pub file_statuses: std::sync::Arc<HashMap<PathBuf, ChangeKind>>,
    pub all_expanded: bool,
    pub commits_collapsed: bool,
    pub files_collapsed: bool,
    pub plugin_section_collapsed: bool,
    pub pane_stack: Entity<AccordionPaneStackState>,
    pub plugin_section: Option<(AnyElement, AnyElement)>,
    pub extra_plugin_sections: Vec<(gpui_kit::SharedString, AnyElement)>,
    pub files_body_override: Option<AnyElement>,
}

pub struct CommitDetailCallbacks {
    pub on_select_commit_path: CommitPathCallback,
    pub on_select_comparison_path: CommitPathCallback,
    pub on_append_open_with: CommitOpenWithMenuCallback,
    pub on_copy_path: CommitFilePathCallback,
    pub on_swap_comparison: CommitActionCallback,
    pub on_set_file_tree_view: CommitFileTreeViewCallback,
    pub on_set_all_expanded: CommitBoolCallback,
    pub on_toggle_commits_collapsed: CommitActionCallback,
    pub on_toggle_files_collapsed: CommitActionCallback,
    pub on_close: CommitActionCallback,
    pub on_decorate_text: Option<CommitDecorateTextCallback>,
    pub on_open_url: Option<CommitOpenUrlCallback>,
    pub on_load_commit_body: Option<CommitLoadBodyCallback>,
    pub on_resolve_author: Option<CommitResolveAuthorCallback>,
}

pub(super) fn commits_section_header(
    title: String,
    collapsed: bool,
    on_toggle: CommitActionCallback,
    on_close: CommitActionCallback,
    colors: ThemeColor,
) -> AnyElement {
    let close_button = Button::new("close-commit-detail")
        .debug_selector(|| "close-commit-detail".into())
        .ghost()
        .compact()
        .icon(Icon::new(IconName::Close).size_3p5())
        .tooltip(crate::t!("commit_detail.close").to_string())
        .on_click(move |_, _, cx| on_close(cx))
        .into_any_element();

    collapsible_section_header(
        "commit-summary-section-header",
        title,
        Some("commit-detail-title"),
        None,
        collapsed,
        on_toggle,
        Some(close_button),
        colors,
    )
}

pub fn render(
    mut props: CommitDetailProps,
    callbacks: CommitDetailCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let tab = &props.tab;
    let target = tab.read(cx).comparison_target();
    let pair = target.and_then(|target| match target {
        Comparison::Commits(pair) => Some(pair),
        Comparison::WorkingTree { .. } => None,
    });
    let selected = tab.read(cx).selected_commit();
    let commit = selected
        .and_then(|selected| tab.read(cx).commit_by_oid(selected))
        .cloned();
    let colors = cx.theme().colors;
    let title = if matches!(target, Some(Comparison::WorkingTree { .. })) {
        crate::t!("commit_detail.working_tree_comparison").to_string()
    } else if pair.is_some() {
        crate::t!("commit_detail.two_selected").to_string()
    } else {
        crate::t!("commit_detail.title").to_string()
    };

    let files_body_override = props.files_body_override.take();
    let panes: Option<Vec<AccordionPane>> = if target.is_some() {
        Some(render_comparison_panes(
            &props,
            &callbacks,
            target,
            pair,
            title.clone(),
            files_body_override,
            cx,
        ))
    } else {
        commit.map(|commit| {
            render_single_commit_panes(
                &props,
                &callbacks,
                commit,
                title.clone(),
                files_body_override,
                cx,
            )
        })
    };

    let content: AnyElement = match panes {
        Some(mut panes) => {
            if let Some((section_header, section_body)) = props.plugin_section {
                panes.push(AccordionPane {
                    id: "cd-plugin-section",
                    header: section_header,
                    body: Some(section_body),
                    expanded: !props.plugin_section_collapsed,
                    min_height: 160.0,
                    max_height: None,
                });
            }
            render_accordion_pane_stack(
                "commit-detail-pane-stack",
                props.pane_stack,
                panes,
                window,
                cx,
            )
        }
        None => empty_state(colors),
    };

    div()
        .size_full()
        .min_h_0()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .flex()
        .flex_col()
        .child(div().flex_1().min_h_0().min_w_0().child(content))
        .children(props.extra_plugin_sections.into_iter().map(|(id, body)| {
            div()
                .id(id)
                .flex_shrink_0()
                .border_t_1()
                .border_color(colors.border)
                .child(body)
        }))
}

pub fn render_files_body(
    tab: &Entity<RepoTab>,
    commit_file_tree: Entity<TreeState>,
    comparison_file_tree: Entity<TreeState>,
    file_statuses: std::sync::Arc<HashMap<PathBuf, ChangeKind>>,
    callbacks: &CommitDetailCallbacks,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let tab_state = tab.read(cx);
    if let Some(target) = tab_state.comparison_target() {
        let files = tab_state.comparison_files(target).unwrap_or_default();
        let loading = tab_state.comparison_files_loading(target);
        file_tree_section_body(
            comparison_file_tree,
            files,
            file_statuses,
            loading,
            callbacks.on_append_open_with.clone(),
            callbacks.on_copy_path.clone(),
            colors,
            callbacks.on_select_comparison_path.clone(),
        )
    } else if let Some(oid) = tab_state.selected_commit() {
        let files = tab_state.commit_files(oid).unwrap_or_default();
        let loading = tab_state.commit_files_loading(oid);
        file_tree_section_body(
            commit_file_tree,
            files,
            file_statuses,
            loading,
            callbacks.on_append_open_with.clone(),
            callbacks.on_copy_path.clone(),
            colors,
            callbacks.on_select_commit_path.clone(),
        )
    } else {
        div().size_full().into_any_element()
    }
}

fn render_single_commit_panes(
    props: &CommitDetailProps,
    callbacks: &CommitDetailCallbacks,
    commit: CommitInfo,
    commits_title: String,
    files_body_override: Option<AnyElement>,
    cx: &App,
) -> Vec<AccordionPane> {
    let oid = commit.oid;
    let tab_state = props.tab.read(cx);
    let ref_metadata = tab_state.ref_slot_metadata();
    let files = tab_state.commit_files(oid).unwrap_or_default();
    let loading = tab_state.commit_files_loading(oid);
    let colors = cx.theme().colors;
    let all_expanded = props.all_expanded;
    let has_ref_badges = !build_ref_slot_badges(&commit.refs, &ref_metadata).is_empty()
        || commit_owner_badges(tab_state, oid, &ref_metadata).is_some();
    let single_card_pane_height =
        single_commit_pane_height(f32::from(cx.theme().font_size), has_ref_badges);

    let commits_header = commits_section_header(
        commits_title,
        props.commits_collapsed,
        callbacks.on_toggle_commits_collapsed.clone(),
        callbacks.on_close.clone(),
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
            &props.tab,
            &ref_metadata,
            colors.info,
            colors,
            callbacks,
            cx,
        ))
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
            on_append_open_with: callbacks.on_append_open_with.clone(),
            on_copy_path: callbacks.on_copy_path.clone(),
        },
        files_body_override,
        colors,
        callbacks.on_select_commit_path.clone(),
    );

    vec![
        AccordionPane {
            id: "cd-commits",
            header: commits_header,
            body: Some(commits_body),
            expanded: !props.commits_collapsed,
            min_height: 112.0,
            max_height: Some(single_card_pane_height),
        },
        AccordionPane {
            id: "cd-files",
            header: files_header,
            body: Some(files_body),
            expanded: !props.files_collapsed,
            min_height: 130.0,
            max_height: None,
        },
    ]
}

use comparison::*;
use files_section::*;

fn centered_message(message: &str, colors: ThemeColor) -> AnyElement {
    div()
        .size_full()
        .flex_1()
        .min_h(gpui_kit::rems(5.0))
        .px_3()
        .flex()
        .items_center()
        .justify_center()
        .text_center()
        .text_color(colors.muted_foreground)
        .child(message.to_owned())
        .into_any_element()
}

fn empty_state(colors: ThemeColor) -> AnyElement {
    div()
        .size_full()
        .flex_1()
        .px_3()
        .flex()
        .items_center()
        .justify_center()
        .text_center()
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

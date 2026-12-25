//! Thin GitHunk adapter bridging `Entity<RepoTab>`, `SidebarHost`,
//! `commit_menu`, `githunk_plugin_api::TextDecoration`, and shell actions to
//! the standalone [`githunk_commit_graph`] crate.

use std::rc::Rc;

use githunk_core::GraphLayout;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::ThemeColor;
use gpui_kit::component::input::InputState;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::prelude::InteractiveElement as _;
use gpui_kit::{AnyElement, App, Entity, ScrollHandle, SharedString, Window};

pub use githunk_commit_graph::{
    AuthorFilterComboboxState, AuthorFilterStore, CommitAuthor, CommitAuthorAvatarResolver,
    CommitGraphBodyView, CommitGraphColumn, DEFAULT_COLUMN_WIDTHS, DragInsertSide,
    MergeParentState, RefSlotBadge, RefSlotMetadata, SelectedCommits, WipRowState,
    available_table_width_for, build_ref_slot_badges, compute_commit_branch_owners, format_date,
    reset_column_widths_for, resize_column_widths_for, reveal_commit_lane, wip_row_for,
};

use crate::state::RepoTab;
use crate::ui::commit_detail::{OpenUrlCallback, TextDecoratorCallback};
use crate::ui::sidebar::SidebarHost;

pub type GraphBoolQueryFn = githunk_commit_graph::GraphBoolQueryFn;
pub type GraphActionFn = githunk_commit_graph::GraphActionFn;
pub type GraphWindowActionFn = githunk_commit_graph::GraphWindowActionFn;
pub type GraphBranchFn = githunk_commit_graph::GraphBranchFn;
pub type GraphWindowBranchFn = githunk_commit_graph::GraphWindowBranchFn;
pub type GraphOidFn = githunk_commit_graph::GraphOidFn;
pub type GraphWindowOidFn = githunk_commit_graph::GraphWindowOidFn;
pub type GraphOffsetYFn = githunk_commit_graph::GraphOffsetYFn;
pub type GraphStartResizeFn = githunk_commit_graph::GraphStartResizeFn;
pub type GraphDragResizeFn = githunk_commit_graph::GraphDragResizeFn;
pub type GraphColumnFn = githunk_commit_graph::GraphColumnFn;
pub type GraphColumnDragMoveFn = githunk_commit_graph::GraphColumnDragMoveFn;
pub type GraphColumnDropFn = githunk_commit_graph::GraphColumnDropFn;
pub type GraphBoolActionFn = githunk_commit_graph::GraphBoolActionFn;
pub type GraphSearchOptionsFn = githunk_commit_graph::GraphSearchOptionsFn;

#[derive(Clone)]
pub struct CommitGraphBodyHost {
    pub is_resizing: GraphBoolQueryFn,
    pub on_select_working_tree: GraphActionFn,
    pub on_toggle_working_tree_selection: GraphWindowActionFn,
    pub on_checkout_local_branch: GraphBranchFn,
    pub on_checkout_remote_branch: GraphWindowBranchFn,
    pub on_toggle_commit_selection: GraphWindowOidFn,
    pub on_select_commit: GraphOidFn,
    pub on_scroll_offset_y: GraphOffsetYFn,
    pub on_load_more: GraphActionFn,
    pub on_stash_changes: GraphActionFn,
    pub on_stage_all: GraphActionFn,
    pub on_unstage_all: GraphActionFn,
    pub on_discard_all: GraphWindowActionFn,
    pub on_decorate_text: Option<TextDecoratorCallback>,
    pub on_open_url: Option<OpenUrlCallback>,
    pub author_avatar_resolver: Option<CommitAuthorAvatarResolver>,
    pub sidebar_host: SidebarHost,
}

pub struct CommitGraphProps<'a> {
    pub tab: Entity<RepoTab>,
    pub body_view: Entity<CommitGraphBodyView>,
    pub scroll_handle: ScrollHandle,
    pub horizontal_scroll: ScrollHandle,
    pub column_widths: [f32; 6],
    pub column_order: [CommitGraphColumn; 6],
    pub hidden_columns: &'a [CommitGraphColumn],
    pub column_drag_indicator: Option<(CommitGraphColumn, DragInsertSide)>,
    pub is_resizing: bool,
    pub row_height: &'a mut f32,
    pub lane_step: &'a mut f32,
    pub offset_y: &'a mut f32,
    pub commit_search_input: &'a Entity<InputState>,
    pub commit_search_open: bool,
    pub highlight_commit_chain: bool,
    pub author_filter: AnyElement,
    pub bisect_banner: Option<AnyElement>,
}

pub struct CommitGraphCallbacks {
    pub body_host: CommitGraphBodyHost,
    pub on_start_resize: GraphStartResizeFn,
    pub on_drag_resize: GraphDragResizeFn,
    pub on_end_resize: GraphActionFn,
    pub on_reset_column_width: GraphColumnFn,
    pub on_drag_column_move: GraphColumnDragMoveFn,
    pub on_drop_column: GraphColumnDropFn,
    pub on_toggle_column_visibility: GraphColumnFn,
    pub on_reset_columns: GraphActionFn,
    pub on_scroll_to_top: GraphActionFn,
    pub on_step_search: GraphBoolActionFn,
    pub on_set_search_options: GraphSearchOptionsFn,
    pub on_clear_search: GraphWindowActionFn,
    pub on_clear_visibility: GraphActionFn,
}

pub fn commit_row_offset_for_tab(tab: &RepoTab) -> usize {
    let Some(history) = tab.history() else {
        return 0;
    };
    let Some(layout) = tab.graph_layout() else {
        return 0;
    };
    let (change_count, merge_head) = tab.graph_wip_display();
    usize::from(wip_row_for(history, layout, change_count, merge_head).is_some())
}

pub fn commit_lane_color(tab: &RepoTab, oid: [u8; 20], colors: ThemeColor) -> gpui_kit::Hsla {
    let Some(layout): Option<&std::sync::Arc<GraphLayout>> = tab.graph_layout() else {
        return colors.info;
    };
    let Some(index) = tab.commit_index_by_oid(oid) else {
        return colors.info;
    };
    githunk_commit_graph::commit_lane_color_for(layout, index, colors)
}

pub fn commit_owner_badges(
    tab: &RepoTab,
    oid: [u8; 20],
    ref_metadata: &RefSlotMetadata,
) -> Option<Vec<RefSlotBadge>> {
    let history = tab.history()?;
    let index = tab.commit_index_by_oid(oid)?;
    let owners = tab.commit_branch_owners()?;
    githunk_commit_graph::commit_owner_badges_for(history, index, &owners, ref_metadata)
}

pub fn author_filter_scope_is_active(
    active_tab: Option<&Entity<RepoTab>>,
    cx: &App,
    scope: &(u64, std::path::PathBuf),
) -> bool {
    active_tab.is_some_and(|tab| {
        let tab = tab.read(cx);
        tab.id == scope.0 && tab.active_worktree == scope.1
    })
}

pub fn author_filter_control<H: 'static>(
    store: AuthorFilterStore<'_>,
    cx: &mut gpui_kit::Context<H>,
    window: &mut Window,
    tab: Entity<RepoTab>,
    on_change: impl Fn(&mut H, &(u64, std::path::PathBuf), &[String], &mut gpui_kit::Context<H>)
    + 'static,
) -> AnyElement {
    let (scope, authors, selected) = {
        let tab_ref = tab.read(cx);
        (
            (tab_ref.id, tab_ref.active_worktree.clone()),
            tab_ref.commit_authors(),
            tab_ref.selected_commit_author_identities().to_vec(),
        )
    };
    githunk_commit_graph::author_filter_control(
        store, cx, window, scope, authors, &selected, on_change,
    )
}

fn stash_reference_for_commit(commit: &githunk_core::CommitInfo, tab: &RepoTab) -> Option<String> {
    if let Some(snapshot) = tab.snapshot.as_ref()
        && let Some(stash) = snapshot
            .stashes
            .iter()
            .find(|stash| stash.oid == commit.oid)
    {
        return Some(stash.reference.clone());
    }
    commit.refs.iter().find_map(|reference| {
        if let Some(rest) = reference.strip_prefix("refs/stash@{") {
            Some(format!("stash@{{{rest}"))
        } else if reference.starts_with("stash@{") {
            Some(reference.clone())
        } else if reference == "refs/stash" {
            Some("stash@{0}".to_owned())
        } else {
            None
        }
    })
}

fn working_tree_context_menu(
    menu: gpui_kit::component::menu::PopupMenu,
    on_stash_changes: GraphActionFn,
    on_stage_all: GraphActionFn,
    on_unstage_all: GraphActionFn,
    on_discard_all: GraphWindowActionFn,
    tab: Entity<RepoTab>,
    cx: &App,
) -> gpui_kit::component::menu::PopupMenu {
    let (busy, has_unstaged, has_staged) = {
        let tab = tab.read(cx);
        let changes = tab.changes();
        (
            tab.busy.is_some(),
            changes.iter().any(|change| change.unstaged.is_some()),
            changes.iter().any(|change| change.staged.is_some()),
        )
    };
    menu.item(
        PopupMenuItem::new(crate::t!("toolbar.stash").to_string())
            .icon(AssetIconName::ArchiveRestore)
            .disabled(busy || (!has_unstaged && !has_staged))
            .on_click(move |_, _, cx| on_stash_changes(cx)),
    )
    .item(
        PopupMenuItem::new(crate::t!("files.stage_all").to_string())
            .icon(AssetIconName::Plus)
            .disabled(busy || !has_unstaged)
            .on_click(move |_, _, cx| on_stage_all(cx)),
    )
    .item(
        PopupMenuItem::new(crate::t!("files.unstage_all").to_string())
            .icon(AssetIconName::Minus)
            .disabled(busy || !has_staged)
            .on_click(move |_, _, cx| on_unstage_all(cx)),
    )
    .separator()
    .item(
        PopupMenuItem::new(crate::t!("files.discard_all").to_string())
            .icon(AssetIconName::Trash)
            .disabled(busy || (!has_unstaged && !has_staged))
            .on_click(move |_, window, cx| on_discard_all(window, cx)),
    )
}

pub fn render(
    props: CommitGraphProps<'_>,
    callbacks: CommitGraphCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> impl gpui_kit::IntoElement {
    let tab = props.tab;
    let (data, context_scope, history_for_menu) = {
        let t = tab.read(cx);
        let commits = t.history().cloned();
        let layout = t.graph_layout().cloned();
        let tab_loading = t.loading && t.snapshot.is_none() && commits.is_none();
        let (working_tree_change_count, merge_head) = t.graph_wip_display();
        let working_tree_selected = (t.selected_commit().is_none()
            && t.comparison_target().is_none())
            || matches!(
                t.comparison_target(),
                Some(crate::state::Comparison::WorkingTree { .. })
            );
        let data = githunk_commit_graph::CommitGraphData {
            tab_id: t.id,
            worktree: t.active_worktree.clone(),
            commits: commits.clone(),
            layout,
            selected_commits: SelectedCommits::new(t.selected_commits(), t.selected_commit()),
            comparison_pair: t.comparison_pair(),
            search_match: t.commit_search_match_oid(),
            search_query: SharedString::from(t.commit_search_query().trim().to_owned()),
            search_options: t.commit_search_options(),
            search_error: t.commit_search_error().map(ToOwned::to_owned),
            search_count: t.commit_search_match_count(),
            search_position: t.commit_search_match_position(),
            author_filter_active: t.commit_author_filter_active(),
            author_filter_matches: t.commit_author_match_oids(),
            history_loading: t.history_loading(),
            tab_loading,
            ref_metadata: t.ref_slot_metadata(),
            working_tree_change_count,
            merge_head,
            working_tree_selected,
            visibility: t.history_visibility().clone(),
        };
        (
            data,
            crate::ui::commit_menu::CommitMenuScope::new(t),
            commits,
        )
    };

    let on_decorate_text = callbacks.body_host.on_decorate_text.map(|cb| {
        Rc::new(move |text: &str, cx: &App| {
            cb(text, cx)
                .into_iter()
                .map(|dec| githunk_commit_graph::SubjectTextDecoration {
                    range: dec.range,
                    label: dec.label,
                    url: dec.url,
                })
                .collect()
        }) as githunk_commit_graph::SubjectTextDecorator
    });

    let menu_tab = tab.clone();
    let menu_sidebar_host = callbacks.body_host.sidebar_host;
    let menu_stash = callbacks.body_host.on_stash_changes;
    let menu_stage_all = callbacks.body_host.on_stage_all;
    let menu_unstage_all = callbacks.body_host.on_unstage_all;
    let menu_discard_all = callbacks.body_host.on_discard_all;
    let on_build_context_menu: githunk_commit_graph::GraphContextMenuBuilder =
        Rc::new(move |menu, target, window, cx| match target {
            githunk_commit_graph::GraphContextMenuTarget::Ref { oid, target } => {
                crate::ui::commit_menu::build_ref_menu(
                    menu,
                    menu_sidebar_host.commit_menu_host.clone(),
                    menu_tab.clone(),
                    context_scope.clone(),
                    Some(oid),
                    target,
                    window,
                    cx,
                )
            }
            githunk_commit_graph::GraphContextMenuTarget::WorkingTree => working_tree_context_menu(
                menu,
                menu_stash.clone(),
                menu_stage_all.clone(),
                menu_unstage_all.clone(),
                menu_discard_all.clone(),
                menu_tab.clone(),
                cx,
            ),
            githunk_commit_graph::GraphContextMenuTarget::Commit {
                oid,
                commit_index,
                fallback_owner_oid,
            } => {
                if let Some(commit_ix) = commit_index
                    && let Some(commit) = history_for_menu
                        .as_ref()
                        .and_then(|h| h.commits.get(commit_ix))
                    && let Some(stash_reference) =
                        stash_reference_for_commit(commit, menu_tab.read(cx))
                {
                    let worktree = menu_tab.read(cx).active_worktree.clone();
                    return crate::ui::sidebar::build_stash_context_menu(
                        menu,
                        menu_sidebar_host.clone(),
                        menu_tab.clone(),
                        worktree,
                        stash_reference,
                        window,
                        cx,
                    );
                }
                crate::ui::commit_menu::build(
                    menu,
                    menu_sidebar_host.commit_menu_host.clone(),
                    menu_tab.clone(),
                    context_scope.clone(),
                    oid,
                    None,
                    fallback_owner_oid,
                    window,
                    cx,
                )
            }
        });

    let on_next_action = callbacks.on_step_search.clone();
    let on_prev_action = callbacks.on_step_search.clone();
    let on_clear_action = callbacks.on_clear_search.clone();
    let decorate_search_overlay: githunk_commit_graph::SearchOverlayDecorator =
        Rc::new(move |el| {
            let on_next = on_next_action.clone();
            let on_prev = on_prev_action.clone();
            let on_clear = on_clear_action.clone();
            el.on_action(move |_: &crate::actions::NextCommitSearchMatch, _, cx| {
                on_next(true, cx);
            })
            .on_action(
                move |_: &crate::actions::PreviousCommitSearchMatch, _, cx| {
                    on_prev(false, cx);
                },
            )
            .on_action(move |_: &crate::actions::ClearCommitSearch, window, cx| {
                on_clear(window, cx);
            })
        });

    let body_host = githunk_commit_graph::CommitGraphBodyHost {
        is_resizing: callbacks.body_host.is_resizing,
        on_select_working_tree: callbacks.body_host.on_select_working_tree,
        on_toggle_working_tree_selection: callbacks.body_host.on_toggle_working_tree_selection,
        on_checkout_local_branch: callbacks.body_host.on_checkout_local_branch,
        on_checkout_remote_branch: callbacks.body_host.on_checkout_remote_branch,
        on_toggle_commit_selection: callbacks.body_host.on_toggle_commit_selection,
        on_select_commit: callbacks.body_host.on_select_commit,
        on_scroll_offset_y: callbacks.body_host.on_scroll_offset_y,
        on_load_more: callbacks.body_host.on_load_more,
        on_decorate_text,
        on_open_url: callbacks.body_host.on_open_url,
        on_build_context_menu: Some(on_build_context_menu),
        author_avatar_resolver: callbacks.body_host.author_avatar_resolver,
    };

    githunk_commit_graph::render(
        githunk_commit_graph::CommitGraphProps {
            data,
            body_view: props.body_view,
            scroll_handle: props.scroll_handle,
            horizontal_scroll: props.horizontal_scroll,
            column_widths: props.column_widths,
            column_order: props.column_order,
            hidden_columns: props.hidden_columns,
            column_drag_indicator: props.column_drag_indicator,
            is_resizing: props.is_resizing,
            row_height: props.row_height,
            lane_step: props.lane_step,
            offset_y: props.offset_y,
            commit_search_input: props.commit_search_input,
            commit_search_open: props.commit_search_open,
            highlight_commit_chain: props.highlight_commit_chain,
            author_filter: props.author_filter,
            bisect_banner: props.bisect_banner,
        },
        githunk_commit_graph::CommitGraphCallbacks {
            body_host,
            on_start_resize: callbacks.on_start_resize,
            on_drag_resize: callbacks.on_drag_resize,
            on_end_resize: callbacks.on_end_resize,
            on_reset_column_width: callbacks.on_reset_column_width,
            on_drag_column_move: callbacks.on_drag_column_move,
            on_drop_column: callbacks.on_drop_column,
            on_toggle_column_visibility: callbacks.on_toggle_column_visibility,
            on_reset_columns: callbacks.on_reset_columns,
            on_scroll_to_top: callbacks.on_scroll_to_top,
            on_step_search: callbacks.on_step_search,
            on_set_search_options: callbacks.on_set_search_options,
            on_clear_search: callbacks.on_clear_search,
            on_clear_visibility: callbacks.on_clear_visibility,
            decorate_search_overlay: Some(decorate_search_overlay),
        },
        window,
        cx,
    )
}

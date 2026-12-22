use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tree::{Tree, TreeState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, SharedString, div, px};

use crate::tree_builder::{ChangeSection, FileTreeView};

use super::*;

pub fn render_changed_files_toolbar(
    props: &FileTreeProps<'_>,
    callbacks: &FileTreeCallbacks,
    cx: &App,
) -> gpui_kit::AnyElement {
    let total = props.changes.len();
    let busy = props.busy;
    let working_tree_loading = props.working_tree_loading;
    let view = props.view;
    let colors = cx.theme().colors;
    let all_expanded = props.index.all_expanded;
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
    let on_set_view = callbacks.on_set_view.clone();
    let on_set_all_expanded = callbacks.on_set_all_expanded.clone();
    let on_discard_all = callbacks.on_discard_all.clone();

    div()
        .h_9()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .border_b_1()
        .border_color(colors.sidebar_border)
        .child(if working_tree_loading {
            div().flex_1().min_w_0().child(
                Skeleton::new()
                    .w(px(96.0))
                    .h(px(12.0))
                    .rounded_sm()
                    .secondary(),
            )
        } else {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(rust_i18n::t!("files.changed_count", count = total).to_string())
        })
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_0p5()
                .child(
                    Button::new("toggle-changed-files-view")
                        .icon(Icon::new(view_icon))
                        .small()
                        .ghost()
                        .accessibility_label(view_label.clone())
                        .tooltip(view_label)
                        .on_click(move |_, _, cx| on_set_view(view.toggled(), cx)),
                )
                .child(
                    Button::new("toggle-all-file-items")
                        .icon(Icon::new(expansion_icon))
                        .small()
                        .ghost()
                        .disabled(busy || total == 0)
                        .accessibility_label(expansion_label.clone())
                        .tooltip(expansion_label)
                        .on_click(move |_, _, cx| on_set_all_expanded(!all_expanded, cx)),
                )
                .child(
                    Button::new("discard-all-changes")
                        .icon(Icon::new(AssetIconName::Trash))
                        .small()
                        .ghost()
                        .loading(props.discarding_all)
                        .disabled(busy || total == 0)
                        .accessibility_label(rust_i18n::t!("files.discard_all").to_string())
                        .tooltip(rust_i18n::t!("files.discard_all").to_string())
                        .on_click(move |_, window, cx| on_discard_all(window, cx)),
                ),
        )
        .into_any_element()
}

pub fn render_change_section_header(
    section: ChangeSection,
    expanded: bool,
    on_toggle_expanded: FileTreeActionCallback,
    props: &FileTreeProps<'_>,
    callbacks: &FileTreeCallbacks,
    cx: &App,
) -> gpui_kit::AnyElement {
    let colors = cx.theme().colors;
    let busy = props.busy;
    let count = props.index.section_count(section);
    let in_conflict = props.in_conflict;

    let label = section_title(section, in_conflict);
    let mut actions = div().flex_shrink_0().flex().items_center().gap_1();
    if count > 0 {
        let (action_id, action_label, action_icon, action_loading) = match section {
            ChangeSection::Unstaged => (
                "stage-all-changes",
                rust_i18n::t!("files.stage_all").to_string(),
                IconName::Plus,
                props.staging_all,
            ),
            ChangeSection::Staged => (
                "unstage-all-changes",
                rust_i18n::t!("files.unstage_all").to_string(),
                IconName::Minus,
                props.unstaging_all,
            ),
        };
        let on_stage_all = callbacks.on_stage_all.clone();
        let on_unstage_all = callbacks.on_unstage_all.clone();
        actions = actions.child(
            Button::new(action_id)
                .icon(Icon::new(action_icon))
                .small()
                .ghost()
                .loading(action_loading)
                .disabled(busy)
                .accessibility_label(action_label.clone())
                .tooltip(action_label)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    match section {
                        ChangeSection::Unstaged => on_stage_all(cx),
                        ChangeSection::Staged => on_unstage_all(cx),
                    }
                }),
        );
    }

    div()
        .id(SharedString::from(format!(
            "section-pane-header:{}",
            section.id()
        )))
        .debug_selector(move || format!("section-pane-header-{}", section.id()))
        .h_9()
        .w_full()
        .flex_shrink_0()
        .px_2()
        .bg(colors.sidebar)
        .cursor_pointer()
        .hover(|s| s.bg(colors.list_hover.opacity(0.45)))
        .on_click(move |_, _, cx| on_toggle_expanded(cx))
        .flex()
        .items_center()
        .gap_1p5()
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .child(
            Icon::new(if expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .size_3p5()
            .flex_shrink_0()
            .text_color(colors.muted_foreground),
        )
        .child(div().flex_1().min_w_0().truncate().child(label))
        .child(
            div()
                .flex_shrink_0()
                .px_1p5()
                .py_0p5()
                .rounded_xs()
                .bg(colors.background.opacity(0.65))
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(count.to_string()),
        )
        .child(actions)
        .into_any_element()
}

pub fn render_change_section_body(
    section: ChangeSection,
    props: &FileTreeProps<'_>,
    tree_state: Entity<TreeState>,
    callbacks: &FileTreeCallbacks,
    cx: &App,
) -> gpui_kit::AnyElement {
    let colors = cx.theme().colors;
    let busy = props.busy;
    let working_tree_loading = props.working_tree_loading;
    let count = props.index.section_count(section);
    let in_conflict = props.in_conflict;
    let (conflicted_paths, conflicted_submodules) = conflict_sets(props.changes, props.submodules);

    if working_tree_loading {
        file_list_skeleton().into_any_element()
    } else if count == 0 {
        let empty_label = section_empty_title(section, in_conflict);
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px_3()
            .text_xs()
            .text_color(colors.muted_foreground.opacity(0.8))
            .child(empty_label)
            .into_any_element()
    } else {
        let row_ctx = super::rows::ChangeRowCallbacks {
            busy,
            tree_state: tree_state.clone(),
            conflicted_paths: Rc::clone(&conflicted_paths),
            on_stage_path: callbacks.on_stage_path.clone(),
            on_stage_dir: callbacks.on_stage_dir.clone(),
            on_select_path: callbacks.on_select_path.clone(),
        };
        let menu_ctx = super::rows::ChangeMenuCallbacks {
            conflicted_paths: Rc::clone(&conflicted_paths),
            conflicted_submodules: Rc::clone(&conflicted_submodules),
            on_stage_path: callbacks.on_stage_path.clone(),
            on_stage_dir: callbacks.on_stage_dir.clone(),
            on_stash_dir: callbacks.on_stash_dir.clone(),
            on_discard_path: callbacks.on_discard_path.clone(),
            on_stash_path: callbacks.on_stash_path.clone(),
            on_ignore_pattern: callbacks.on_ignore_pattern.clone(),
            on_append_open_with: callbacks.on_append_open_with.clone(),
            on_copy_path: callbacks.on_copy_path.clone(),
            on_create_patch: callbacks.on_create_patch.clone(),
            on_delete_path: callbacks.on_delete_path.clone(),
            on_resolve_submodule_conflict: callbacks.on_resolve_submodule_conflict.clone(),
        };

        Tree::new(&tree_state, move |_, entry, _, window, cx| {
            super::rows::render_change_item_row(entry, entry.depth(), section, &row_ctx, window, cx)
        })
        .context_menu(move |_, entry, menu, window, cx| {
            super::rows::build_change_item_context_menu(entry, section, menu, &menu_ctx, window, cx)
        })
        .size_full()
        .into_any_element()
    }
}

pub fn render_change_section_pane(
    section: ChangeSection,
    expanded: bool,
    on_toggle_expanded: FileTreeActionCallback,
    props: &FileTreeProps<'_>,
    tree_state: Entity<TreeState>,
    callbacks: &FileTreeCallbacks,
    cx: &App,
) -> (gpui_kit::AnyElement, gpui_kit::AnyElement) {
    let header =
        render_change_section_header(section, expanded, on_toggle_expanded, props, callbacks, cx);
    let body = render_change_section_body(section, props, tree_state, callbacks, cx);
    (header, body)
}

use crate::types::WorkspaceColorExt as _;
use githunk_core::BatchPullStrategy;
use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _, DropdownButton};
use gpui_kit::component::empty::{Empty, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, div, px, rems};
use std::path::PathBuf;

use super::*;

pub fn render(props: HubProps<'_>, callbacks: HubCallbacks, cx: &App) -> AnyElement {
    let theme = cx.theme().clone();
    let colors = theme.colors;
    let is_dark = theme.is_dark();
    let busy = props.busy_message.is_some();
    let preferred_app = props.preferred_open_in_app;
    let installed_apps = props.installed_open_in_apps;

    let on_open_picker = callbacks.on_open_picker.clone();
    let on_plugin_action = callbacks.on_plugin_action.clone();
    let on_clone_repo = callbacks.on_clone_repo.clone();
    let on_init_repo = callbacks.on_init_repo.clone();
    let on_create_workspace = callbacks.on_create_workspace.clone();

    let active_filter = if props.has_remote_repos {
        props.origin_filter
    } else {
        HubOriginFilter::All
    };
    let repo_section = if props.should_group {
        let mut sections = v_flex().id("hub-workspace-groups").gap_3();
        let mut any_visible = false;
        for mut group in props.grouped.groups {
            if active_filter != HubOriginFilter::All {
                group.repositories.retain(|p| {
                    repo_matches_origin_filter(p, &props.repo_origin_meta, active_filter)
                });
                if group.repositories.is_empty() {
                    continue;
                }
            }
            any_visible = true;
            let ws = group.workspace;
            let ws_id = ws.id.clone();
            let accent = ws.color.accent(is_dark);
            let soft_bg = ws.color.soft_bg(is_dark);
            let pill_fg = ws.color.pill_fg(is_dark);
            let collapsed = ws.collapsed_in_home;
            let repo_count = group.repositories.len();

            let toggle_id = ws_id.clone();
            let on_toggle = callbacks.on_toggle_workspace.clone();
            let open_all_id = ws_id.clone();
            let on_open_all = callbacks.on_open_workspace_all.clone();
            let edit_id = ws_id.clone();
            let on_edit = callbacks.on_edit_workspace.clone();
            let delete_id = ws_id.clone();
            let on_delete = callbacks.on_delete_workspace.clone();

            let header = h_flex()
                .id(SharedString::from(format!("hub-workspace-header:{ws_id}")))
                .w_full()
                .items_center()
                .justify_between()
                .px_3()
                .py_2()
                .bg(soft_bg)
                .border_b_1()
                .border_color(if collapsed {
                    gpui_kit::transparent_black()
                } else {
                    colors.border
                })
                .child(
                    h_flex()
                        .id(SharedString::from(format!("hub-workspace-toggle:{ws_id}")))
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                            on_toggle(toggle_id.clone(), window, cx);
                        })
                        .child(
                            Icon::new(if collapsed {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            })
                            .size_4()
                            .text_color(colors.muted_foreground),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .px_2()
                                .py(px(2.0))
                                .rounded_md()
                                .bg(accent)
                                .text_color(pill_fg)
                                .text_xs()
                                .font_semibold()
                                .child(ws.name.clone()),
                        )
                        .child(div().text_xs().text_color(colors.muted_foreground).child(
                            crate::t!("workspace.repo_count", count = repo_count).to_string(),
                        )),
                )
                .child({
                    let is_pulling = props.pulling_workspaces.contains(&ws_id);
                    let pull_ff_id = ws_id.clone();
                    let on_pull_ff = callbacks.on_batch_pull_workspace.clone();
                    let pull_rebase_id = ws_id.clone();
                    let on_pull_rebase = callbacks.on_batch_pull_workspace.clone();
                    h_flex()
                        .items_center()
                        .gap_1()
                        .when(repo_count > 0, |row| {
                            row.child(
                                Button::new(SharedString::from(format!("hub-ws-pull-all:{ws_id}")))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::CloudDownload))
                                    .label(
                                        if is_pulling {
                                            crate::t!("workspace.pulling_all")
                                        } else {
                                            crate::t!("workspace.pull_all")
                                        }
                                        .to_string(),
                                    )
                                    .tooltip(crate::t!("workspace.pull_all_ff_tooltip").to_string())
                                    .disabled(is_pulling)
                                    .on_click(move |_, window, cx| {
                                        on_pull_ff(
                                            pull_ff_id.clone(),
                                            BatchPullStrategy::FastForwardOnly,
                                            window,
                                            cx,
                                        );
                                    }),
                            )
                            .child(
                                Button::new(SharedString::from(format!(
                                    "hub-ws-pull-rebase:{ws_id}"
                                )))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::GitBranch))
                                .tooltip(crate::t!("workspace.pull_all_rebase_tooltip").to_string())
                                .disabled(is_pulling)
                                .on_click(
                                    move |_, window, cx| {
                                        on_pull_rebase(
                                            pull_rebase_id.clone(),
                                            BatchPullStrategy::RebaseAutostash,
                                            window,
                                            cx,
                                        );
                                    },
                                ),
                            )
                            .child(
                                Button::new(SharedString::from(format!("hub-ws-open-all:{ws_id}")))
                                    .ghost()
                                    .xsmall()
                                    .label(crate::t!("workspace.open_all").to_string())
                                    .on_click(move |_, window, cx| {
                                        on_open_all(open_all_id.clone(), window, cx);
                                    }),
                            )
                        })
                        .child(
                            Button::new(SharedString::from(format!("hub-ws-edit:{ws_id}")))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::Settings))
                                .tooltip(crate::t!("workspace.edit").to_string())
                                .on_click(move |_, window, cx| {
                                    on_edit(edit_id.clone(), window, cx);
                                }),
                        )
                        .child(
                            Button::new(SharedString::from(format!("hub-ws-delete:{ws_id}")))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::Close))
                                .tooltip(crate::t!("workspace.delete").to_string())
                                .on_click(move |_, window, cx| {
                                    on_delete(delete_id.clone(), window, cx);
                                }),
                        )
                });

            let drop_ws_id = ws_id.clone();
            let on_drop_assign = callbacks.on_assign_repo.clone();
            let card = v_flex()
                .id(SharedString::from(format!("hub-workspace-card:{ws_id}")))
                .w_full()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(colors.border)
                .overflow_hidden()
                .drag_over::<DraggedHubRepo>(move |style, _, _, cx| {
                    style.border_color(cx.theme().colors.drag_border).bg(cx
                        .theme()
                        .colors
                        .accent
                        .opacity(0.18))
                })
                .on_drop(move |dragged: &DraggedHubRepo, _window, cx| {
                    on_drop_assign(dragged.path.clone(), Some(drop_ws_id.clone()), cx);
                })
                .child(header)
                .when(!collapsed, |card| {
                    if group.repositories.is_empty() {
                        card.child(
                            div()
                                .px_4()
                                .py_3()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(crate::t!("workspace.empty_group").to_string()),
                        )
                    } else {
                        let prefix = format!("hub-ws-{ws_id}");
                        card.child(div().p_2().child(render_repo_grid(
                            &prefix,
                            group.repositories,
                            &props.display_names,
                            &props.repo_statuses,
                            &props.repo_sync_meta,
                            &props.repo_origin_meta,
                            &props.batch_pull_states,
                            Some(accent),
                            preferred_app.as_ref(),
                            &installed_apps,
                            callbacks.on_open_repo.clone(),
                            callbacks.on_open_in_app.clone(),
                            callbacks.on_open_url.clone(),
                            callbacks.on_rename_repo.clone(),
                            callbacks.on_remove_repo.clone(),
                            cx,
                        )))
                    }
                });

            sections = sections.child(card);
        }

        let filtered_ungrouped: Vec<PathBuf> = props
            .grouped
            .ungrouped
            .into_iter()
            .filter(|p| repo_matches_origin_filter(p, &props.repo_origin_meta, active_filter))
            .take(20)
            .collect();
        if !filtered_ungrouped.is_empty() {
            any_visible = true;
            let ungrouped = filtered_ungrouped;
            let ungrouped_count = ungrouped.len();
            let on_drop_ungrouped = callbacks.on_assign_repo.clone();
            let ungrouped_card = v_flex()
                .id("hub-workspace-ungrouped")
                .w_full()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(colors.border)
                .overflow_hidden()
                .drag_over::<DraggedHubRepo>(move |style, _, _, cx| {
                    style.border_color(cx.theme().colors.drag_border).bg(cx
                        .theme()
                        .colors
                        .accent
                        .opacity(0.18))
                })
                .on_drop(move |dragged: &DraggedHubRepo, _window, cx| {
                    on_drop_ungrouped(dragged.path.clone(), None, cx);
                })
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .bg(colors.group_box)
                        .border_b_1()
                        .border_color(colors.border)
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(colors.muted_foreground)
                                .child(crate::t!("workspace.ungrouped").to_string()),
                        )
                        .child(div().text_xs().text_color(colors.muted_foreground).child(
                            crate::t!("workspace.repo_count", count = ungrouped_count).to_string(),
                        )),
                )
                .child(div().p_2().child(render_repo_grid(
                    "hub-ungrouped",
                    ungrouped,
                    &props.display_names,
                    &props.repo_statuses,
                    &props.repo_sync_meta,
                    &props.repo_origin_meta,
                    &props.batch_pull_states,
                    None,
                    preferred_app.as_ref(),
                    &installed_apps,
                    callbacks.on_open_repo.clone(),
                    callbacks.on_open_in_app.clone(),
                    callbacks.on_open_url.clone(),
                    callbacks.on_rename_repo.clone(),
                    callbacks.on_remove_repo.clone(),
                    cx,
                )));
            sections = sections.child(ungrouped_card);
        }

        if !any_visible && active_filter != HubOriginFilter::All {
            Empty::new()
                .header(
                    EmptyHeader::new()
                        .media(
                            EmptyMedia::new()
                                .with_variant(EmptyMediaVariant::Icon)
                                .child(Icon::new(IconName::FolderGit2)),
                        )
                        .title(
                            EmptyTitle::new().child(crate::t!("hub.empty_filtered").to_string()),
                        ),
                )
                .into_any_element()
        } else {
            sections.into_any_element()
        }
    } else {
        let recent: Vec<PathBuf> = props
            .recent
            .into_iter()
            .filter(|p| repo_matches_origin_filter(p, &props.repo_origin_meta, active_filter))
            .take(20)
            .collect();
        if recent.is_empty() {
            let empty_title = if active_filter != HubOriginFilter::All {
                crate::t!("hub.empty_filtered").to_string()
            } else {
                crate::t!("hub.empty_recent").to_string()
            };
            Empty::new()
                .header(
                    EmptyHeader::new()
                        .media(
                            EmptyMedia::new()
                                .with_variant(EmptyMediaVariant::Icon)
                                .child(Icon::new(IconName::FolderGit2)),
                        )
                        .title(EmptyTitle::new().child(empty_title)),
                )
                .into_any_element()
        } else {
            div()
                .id("hub-recent-list")
                .w_full()
                .child(render_repo_grid(
                    "hub-recent",
                    recent,
                    &props.display_names,
                    &props.repo_statuses,
                    &props.repo_sync_meta,
                    &props.repo_origin_meta,
                    &props.batch_pull_states,
                    None,
                    preferred_app.as_ref(),
                    &installed_apps,
                    callbacks.on_open_repo.clone(),
                    callbacks.on_open_in_app.clone(),
                    callbacks.on_open_url.clone(),
                    callbacks.on_rename_repo.clone(),
                    callbacks.on_remove_repo.clone(),
                    cx,
                ))
                .into_any_element()
        }
    };

    let single_workspace_chip = (props.workspaces.len() == 1).then(|| {
        let ws = props.workspaces[0].clone();
        let ws_id = ws.id.clone();
        let pull_ws_id = ws_id.clone();
        let is_pulling = props.pulling_workspaces.contains(&ws_id);
        let accent = ws.color.accent(is_dark);
        let pill_fg = ws.color.pill_fg(is_dark);
        let on_edit = callbacks.on_edit_workspace.clone();
        let on_pull = callbacks.on_batch_pull_workspace.clone();
        h_flex()
            .items_center()
            .gap_1()
            .child(
                Button::new("hub-single-workspace-chip")
                    .ghost()
                    .xsmall()
                    .tooltip(crate::t!("workspace.edit").to_string())
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .px_2()
                            .py(px(2.0))
                            .rounded_md()
                            .bg(accent)
                            .text_color(pill_fg)
                            .text_xs()
                            .font_semibold()
                            .child(ws.name),
                    )
                    .on_click(move |_, window, cx| on_edit(ws_id.clone(), window, cx)),
            )
            .child(
                Button::new("hub-single-workspace-pull-all")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::CloudDownload))
                    .label(
                        if is_pulling {
                            crate::t!("workspace.pulling_all")
                        } else {
                            crate::t!("workspace.pull_all")
                        }
                        .to_string(),
                    )
                    .tooltip(crate::t!("workspace.pull_all_ff_tooltip").to_string())
                    .disabled(is_pulling)
                    .on_click(move |_, window, cx| {
                        on_pull(
                            pull_ws_id.clone(),
                            BatchPullStrategy::FastForwardOnly,
                            window,
                            cx,
                        );
                    }),
            )
    });

    let on_create_ws_header = callbacks.on_create_workspace.clone();
    let on_refresh_statuses = callbacks.on_refresh_statuses.clone();

    let header = h_flex()
        .id("hub-header")
        .h_11()
        .flex_shrink_0()
        .px_4()
        .items_center()
        .justify_between()
        .gap_3()
        .bg(colors.sidebar)
        .border_b_1()
        .border_color(colors.border)
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    Icon::new(IconName::LayoutDashboard)
                        .size_4()
                        .text_color(colors.primary),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(crate::t!("hub.title").to_string()),
                )
                .when_some(props.busy_message, |row, message| {
                    row.child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .truncate()
                            .child(message.to_owned()),
                    )
                }),
        )
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .child({
                    let open_btn = Button::new("hub-open")
                        .small()
                        .icon(Icon::new(IconName::FolderOpen))
                        .label(crate::t!("hub.open").to_string())
                        .primary()
                        .disabled(busy)
                        .on_click(move |e, w, cx| on_open_picker(e, w, cx));
                    if props.open_repo_dropdown_items.is_empty() {
                        open_btn.into_any_element()
                    } else {
                        let dropdown_items = props.open_repo_dropdown_items;
                        let on_plugin_dropdown = on_plugin_action.clone();
                        DropdownButton::new("hub-open-dropdown")
                            .small()
                            .primary()
                            .disabled(busy)
                            .button(open_btn)
                            .dropdown_menu(move |mut menu, _, _| {
                                for action in &dropdown_items {
                                    let id = action.id.clone();
                                    let label = action.label.clone();
                                    let on_action = on_plugin_dropdown.clone();
                                    let item = if let Some(path) = action.icon_path.clone() {
                                        PopupMenuItem::new(label)
                                            .icon(Icon::empty().path(SharedString::from(path)))
                                            .on_click(move |_, w, cx| on_action(id.clone(), w, cx))
                                    } else {
                                        PopupMenuItem::new(label)
                                            .icon(action.icon)
                                            .on_click(move |_, w, cx| on_action(id.clone(), w, cx))
                                    };
                                    menu = menu.item(item);
                                }
                                menu
                            })
                            .into_any_element()
                    }
                })
                .children(props.plugin_actions.into_iter().map(|action| {
                    let id = action.id.clone();
                    let on_plugin_action = on_plugin_action.clone();
                    let icon = match action.icon_path {
                        Some(path) => Icon::empty().path(SharedString::from(path)),
                        None => Icon::new(action.icon),
                    };
                    Button::new(SharedString::from(format!(
                        "hub-plugin-action:{}",
                        action.id
                    )))
                    .small()
                    .icon(icon)
                    .label(action.label)
                    .outline()
                    .disabled(busy)
                    .on_click(move |_, w, cx| on_plugin_action(id.clone(), w, cx))
                }))
                .child(
                    Button::new("hub-new-workspace")
                        .small()
                        .icon(Icon::new(IconName::Plus))
                        .label(crate::t!("workspace.new").to_string())
                        .outline()
                        .disabled(busy)
                        .on_click(move |e, w, cx| on_create_workspace(e, w, cx)),
                )
                .child(
                    Button::new("hub-clone")
                        .small()
                        .icon(Icon::new(IconName::Download))
                        .label(crate::t!("hub.clone").to_string())
                        .outline()
                        .disabled(busy)
                        .on_click(move |e, w, cx| on_clone_repo(e, w, cx)),
                )
                .child(
                    Button::new("hub-init")
                        .small()
                        .icon(Icon::new(IconName::FolderPlus))
                        .label(crate::t!("hub.init").to_string())
                        .outline()
                        .disabled(busy)
                        .on_click(move |e, w, cx| on_init_repo(e, w, cx)),
                ),
        );

    let body = h_flex()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(props.navigation_rail)
        .child(
            v_flex()
                .id("hub-scroll")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scrollbar()
                .child(
                    v_flex()
                        .id("hub-content")
                        .w_full()
                        .max_w(rems(68.0))
                        .mx_auto()
                        .px(rems(2.5))
                        .py(rems(1.75))
                        .gap(rems(1.25))
                        .when_some(props.open_error, |this, error| {
                            this.child(Alert::error(
                                "hub-open-error",
                                crate::t!("hub.open_error", error = error).to_string(),
                            ))
                        })
                        .child(
                            v_flex()
                                .id("hub-recent")
                                .gap(rems(0.85))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child({
                                            let origin_filter_bar = props.has_remote_repos.then(|| {
                                                let total_count = props.local_repo_count + props.remote_repo_count;
                                                let on_filter = callbacks.on_origin_filter_change.clone();
                                                let make_pill = |id: &'static str, filter: HubOriginFilter, label: String| {
                                                    let active = active_filter == filter;
                                                    let on_filter = on_filter.clone();
                                                    let btn = Button::new(id)
                                                        .xsmall()
                                                        .label(label)
                                                        .on_click(move |_, window, cx| {
                                                            on_filter(filter, window, cx);
                                                        });
                                                    if active {
                                                        btn.secondary().selected(true)
                                                    } else {
                                                        btn.ghost()
                                                    }
                                                };
                                                h_flex()
                                                    .items_center()
                                                    .gap_0p5()
                                                    .p(px(2.0))
                                                    .rounded_md()
                                                    .bg(colors.group_box)
                                                    .border_1()
                                                    .border_color(colors.border.opacity(0.6))
                                                    .child(make_pill(
                                                        "hub-filter-all",
                                                        HubOriginFilter::All,
                                                        crate::t!("hub.filter_all", count = total_count).to_string(),
                                                    ))
                                                    .child(make_pill(
                                                        "hub-filter-local",
                                                        HubOriginFilter::Local,
                                                        crate::t!("hub.filter_local", count = props.local_repo_count).to_string(),
                                                    ))
                                                    .child(make_pill(
                                                        "hub-filter-remote",
                                                        HubOriginFilter::Remote,
                                                        crate::t!("hub.filter_remote", count = props.remote_repo_count).to_string(),
                                                    ))
                                            });
                                            h_flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_semibold()
                                                        .child(crate::t!("hub.recent").to_string()),
                                                )
                                                .when_some(origin_filter_bar, |row, bar| row.child(bar))
                                                .when_some(single_workspace_chip, |row, chip| {
                                                    row.child(chip)
                                                })
                                        })
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_3()
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .text_xs()
                                                        .text_color(colors.muted_foreground)
                                                        .child(
                                                            Icon::new(IconName::ArrowDownToLine)
                                                                .size_3(),
                                                        )
                                                        .child(
                                                            crate::t!("hub.drop_hint").to_string(),
                                                        ),
                                                )
                                                .child(
                                                    Button::new("hub-refresh-statuses")
                                                        .ghost()
                                                        .xsmall()
                                                        .when(!props.refreshing_statuses, |b| {
                                                            b.icon(Icon::new(IconName::RefreshCw))
                                                        })
                                                        .when(props.refreshing_statuses, |b| {
                                                            b.loading(true).loading_icon(Icon::new(
                                                                IconName::RefreshCw,
                                                            ))
                                                        })
                                                        .tooltip(if props.has_pending_hub_batch {
                                                            crate::t!("hub.cancel_queued_syncs")
                                                                .to_string()
                                                        } else {
                                                            crate::t!("hub.refresh_statuses")
                                                                .to_string()
                                                        })
                                                        .disabled(
                                                            props.refreshing_statuses
                                                                && !props.has_pending_hub_batch,
                                                        )
                                                        .on_click(move |e, w, cx| {
                                                            on_refresh_statuses(e, w, cx)
                                                        }),
                                                )
                                                .child(
                                                    Button::new("hub-recent-new-workspace")
                                                        .ghost()
                                                        .xsmall()
                                                        .icon(Icon::new(IconName::Plus))
                                                        .label(
                                                            crate::t!("workspace.new").to_string(),
                                                        )
                                                        .on_click(move |e, w, cx| {
                                                            on_create_ws_header(e, w, cx)
                                                        }),
                                                ),
                                        ),
                                )
                                .child(repo_section),
                        ),
                ),
        );

    v_flex()
        .id("hub")
        .debug_selector(|| "hub".into())
        .flex_1()
        .size_full()
        .min_h_0()
        .overflow_hidden()
        .bg(colors.background)
        .text_color(colors.foreground)
        .child(header)
        .child(body)
        .into_any_element()
}

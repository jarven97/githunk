use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::empty::{Empty, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, ClipboardItem, Context, Hsla, Render, SharedString, Window, div, px, rems};

#[derive(Clone)]
struct DraggedHubRepo {
    path: PathBuf,
    name: String,
}

struct DraggedHubRepoPreview {
    name: String,
}

impl Render for DraggedHubRepoPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        h_flex()
            .items_center()
            .gap_1p5()
            .px_2p5()
            .py_1()
            .rounded_md()
            .bg(colors.popover)
            .text_color(colors.popover_foreground)
            .border_1()
            .border_color(colors.drag_border)
            .shadow_md()
            .text_xs()
            .font_medium()
            .child(Icon::new(IconName::FolderGit2).size_3p5().text_color(colors.primary))
            .child(self.name.clone())
    }
}

use crate::open_in;
use crate::workspaces::{GroupedRepositories, Workspace};

pub(crate) struct HubProps<'a> {
    pub(crate) navigation_rail: AnyElement,
    pub(crate) recent: Vec<PathBuf>,
    pub(crate) workspaces: Vec<Workspace>,
    pub(crate) should_group: bool,
    pub(crate) grouped: GroupedRepositories,
    pub(crate) open_error: Option<&'a str>,
    pub(crate) busy_message: Option<&'a str>,
    pub(crate) open_in_app: Option<&'a str>,
}

pub(crate) struct HubCallbacks {
    pub(crate) on_open_picker: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub(crate) on_clone_repo: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub(crate) on_init_repo: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub(crate) on_open_workspace: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub(crate) on_create_workspace: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub(crate) on_open_repo: Rc<dyn Fn(PathBuf, &mut Window, &mut App)>,
    pub(crate) on_open_in_app: Rc<dyn Fn(PathBuf, &'static str, &mut App)>,
    pub(crate) on_toggle_workspace: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub(crate) on_open_workspace_all: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub(crate) on_edit_workspace: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub(crate) on_delete_workspace: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub(crate) on_assign_repo: Rc<dyn Fn(PathBuf, Option<String>, &mut App)>,
    pub(crate) on_remove_repo: Rc<dyn Fn(PathBuf, &mut App)>,
}

fn render_repo_row(
    id_prefix: &str,
    path: PathBuf,
    accent: Option<Hsla>,
    preferred_app: &open_in::DetectedExternalApp,
    on_open_repo: Rc<dyn Fn(PathBuf, &mut Window, &mut App)>,
    on_open_in_app: Rc<dyn Fn(PathBuf, &'static str, &mut App)>,
    on_remove_repo: Rc<dyn Fn(PathBuf, &mut App)>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let colors = theme.colors;
    let full_path = path.display().to_string();
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned();
    let id = SharedString::from(format!("{id_prefix}:{full_path}"));
    let hover_group = SharedString::from(format!("hub-repo-hover:{id_prefix}:{full_path}"));
    let tooltip = SharedString::from(full_path.clone());

    let preferred_id = preferred_app.id;
    let preferred_label = open_in::display_label(preferred_app);
    let preferred_tooltip = crate::t!("open_in.tooltip", app = preferred_label).to_string();
    let finder_tooltip = crate::t!("files.show_in_finder").to_string();
    let remove_tooltip = crate::t!("hub.remove_repo").to_string();

    let open_click_path = path.clone();
    let open_click_cb = on_open_repo.clone();
    let preferred_path = path.clone();
    let preferred_cb = on_open_in_app.clone();
    let finder_path = path.clone();
    let finder_cb = on_open_in_app.clone();
    let remove_path = path.clone();
    let remove_cb = on_remove_repo.clone();

    let menu_open_path = path.clone();
    let menu_open_cb = on_open_repo;
    let menu_app_path = path.clone();
    let menu_app_cb = on_open_in_app;
    let menu_remove_path = path.clone();
    let menu_remove_cb = on_remove_repo;
    let menu_copy_path = full_path.clone();
    let drag_payload = DraggedHubRepo {
        path: path.clone(),
        name: name.clone(),
    };

    div()
        .id(id.clone())
        .group(hover_group.clone())
        .h(gpui_kit::rems(54.0 / 16.0))
        .w_full()
        .min_w_0()
        .px_3()
        .rounded(theme.radius)
        .border_1()
        .border_color(colors.border.opacity(0.55))
        .bg(colors.background.opacity(0.5))
        .hover(|style| {
            style
                .bg(colors.list_hover.opacity(0.65))
                .border_color(colors.border)
        })
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2p5()
        .on_drag(drag_payload, |drag, _, _, cx| {
            let name = drag.name.clone();
            cx.new(|_| DraggedHubRepoPreview { name })
        })
        .on_click(move |_, window, cx| open_click_cb(open_click_path.clone(), window, cx))
        .context_menu(move |mut menu, _, _| {
            let open_path = menu_open_path.clone();
            let open_cb = menu_open_cb.clone();
            menu = menu
                .item(
                    PopupMenuItem::new(crate::t!("hub.open").to_string())
                        .icon(IconName::FolderGit2)
                        .on_click(move |_, window, cx| open_cb(open_path.clone(), window, cx)),
                )
                .separator();
            for candidate in open_in::installed_apps() {
                let candidate_id = candidate.id;
                let label = open_in::display_label(candidate);
                let icon_app = candidate.clone();
                let item_label = label.clone();
                let app_path = menu_app_path.clone();
                let app_cb = menu_app_cb.clone();
                menu = menu.item(
                    PopupMenuItem::element(move |_, _| {
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .pr_2()
                            .child(open_in::render_app_icon(&icon_app, px(16.0)))
                            .child(div().text_xs().child(item_label.clone()))
                    })
                    .accessibility_label(label)
                    .on_click(move |_, _, cx| app_cb(app_path.clone(), candidate_id, cx)),
                );
            }
            let copy_text = menu_copy_path.clone();
            let remove_path = menu_remove_path.clone();
            let remove_cb = menu_remove_cb.clone();
            menu.separator()
                .item(
                    PopupMenuItem::new(crate::t!("files.copy_path").to_string())
                        .icon(IconName::Copy)
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(crate::t!("hub.remove_repo").to_string())
                        .icon(IconName::Trash)
                        .on_click(move |_, _, cx| {
                            remove_cb(remove_path.clone(), cx);
                        }),
                )
        })
        .child(
            div()
                .size(px(30.0))
                .flex_shrink_0()
                .rounded(theme.radius)
                .bg(accent
                    .map(|c| c.opacity(0.14))
                    .unwrap_or_else(|| colors.group_box))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::FolderGit2)
                        .size_4()
                        .text_color(accent.unwrap_or(colors.muted_foreground)),
                ),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.0))
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .truncate()
                        .text_color(colors.foreground)
                        .child(name),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .truncate()
                        .child(tooltip),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_0p5()
                .opacity(0.0)
                .group_hover(hover_group, |style| style.opacity(1.0))
                .child(
                    Button::new(SharedString::from(format!("hub-repo-editor:{id}")))
                        .ghost()
                        .xsmall()
                        .tooltip(preferred_tooltip)
                        .child(open_in::render_app_icon(preferred_app, px(14.0)))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            preferred_cb(preferred_path.clone(), preferred_id, cx);
                        }),
                )
                .child(
                    Button::new(SharedString::from(format!("hub-repo-finder:{id}")))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(IconName::FolderOpen).size_3p5())
                        .tooltip(finder_tooltip)
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            finder_cb(finder_path.clone(), "finder", cx);
                        }),
                )
                .child(
                    Button::new(SharedString::from(format!("hub-repo-remove:{id}")))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(IconName::Trash).size_3p5())
                        .tooltip(remove_tooltip)
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            remove_cb(remove_path.clone(), cx);
                        }),
                ),
        )
        .into_any_element()
}

fn render_repo_grid(
    id_prefix: &str,
    repos: Vec<PathBuf>,
    accent: Option<Hsla>,
    preferred_app: &open_in::DetectedExternalApp,
    on_open_repo: Rc<dyn Fn(PathBuf, &mut Window, &mut App)>,
    on_open_in_app: Rc<dyn Fn(PathBuf, &'static str, &mut App)>,
    on_remove_repo: Rc<dyn Fn(PathBuf, &mut App)>,
    cx: &App,
) -> AnyElement {
    let cols = if repos.len() > 1 { 2 } else { 1 };
    div()
        .w_full()
        .grid()
        .grid_cols(cols)
        .gap_2()
        .children(repos.into_iter().map(|path| {
            render_repo_row(
                id_prefix,
                path,
                accent,
                preferred_app,
                on_open_repo.clone(),
                on_open_in_app.clone(),
                on_remove_repo.clone(),
                cx,
            )
        }))
        .into_any_element()
}

pub(crate) fn render(
    props: HubProps<'_>,
    callbacks: HubCallbacks,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme().clone();
    let colors = theme.colors;
    let is_dark = theme.is_dark();
    let busy = props.busy_message.is_some();
    let preferred_app = open_in::resolve_selected_app_nonblocking(props.open_in_app);

    let on_open_picker = callbacks.on_open_picker.clone();
    let on_clone_repo = callbacks.on_clone_repo.clone();
    let on_init_repo = callbacks.on_init_repo.clone();
    let on_open_workspace = callbacks.on_open_workspace.clone();
    let on_create_workspace = callbacks.on_create_workspace.clone();

    let repo_section = if props.should_group {
        let mut sections = v_flex().id("hub-workspace-groups").gap_3();
        for group in props.grouped.groups {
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
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(
                                    crate::t!("workspace.repo_count", count = repo_count)
                                        .to_string(),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .when(repo_count > 0, |row| {
                            row.child(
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
                        ),
                );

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
                    style
                        .border_color(cx.theme().colors.drag_border)
                        .bg(cx.theme().colors.accent.opacity(0.18))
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
                            Some(accent),
                            &preferred_app,
                            callbacks.on_open_repo.clone(),
                            callbacks.on_open_in_app.clone(),
                            callbacks.on_remove_repo.clone(),
                            cx,
                        )))
                    }
                });

            sections = sections.child(card);
        }

        if !props.grouped.ungrouped.is_empty() {
            let ungrouped: Vec<PathBuf> = props.grouped.ungrouped.into_iter().take(20).collect();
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
                    style
                        .border_color(cx.theme().colors.drag_border)
                        .bg(cx.theme().colors.accent.opacity(0.18))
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
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(
                                    crate::t!(
                                        "workspace.repo_count",
                                        count = ungrouped_count
                                    )
                                    .to_string(),
                                ),
                        ),
                )
                .child(div().p_2().child(render_repo_grid(
                    "hub-ungrouped",
                    ungrouped,
                    None,
                    &preferred_app,
                    callbacks.on_open_repo.clone(),
                    callbacks.on_open_in_app.clone(),
                    callbacks.on_remove_repo.clone(),
                    cx,
                )));
            sections = sections.child(ungrouped_card);
        }

        sections.into_any_element()
    } else {
        let recent: Vec<PathBuf> = props.recent.into_iter().take(20).collect();
        if recent.is_empty() {
            Empty::new()
                .header(
                    EmptyHeader::new()
                        .media(
                            EmptyMedia::new()
                                .with_variant(EmptyMediaVariant::Icon)
                                .child(Icon::new(IconName::FolderGit2)),
                        )
                        .title(EmptyTitle::new().child(crate::t!("hub.empty_recent").to_string())),
                )
                .into_any_element()
        } else {
            div()
                .id("hub-recent-list")
                .w_full()
                .child(render_repo_grid(
                    "hub-recent",
                    recent,
                    None,
                    &preferred_app,
                    callbacks.on_open_repo.clone(),
                    callbacks.on_open_in_app.clone(),
                    callbacks.on_remove_repo.clone(),
                    cx,
                ))
                .into_any_element()
        }
    };

    let single_workspace_chip = (props.workspaces.len() == 1).then(|| {
        let ws = props.workspaces[0].clone();
        let ws_id = ws.id.clone();
        let accent = ws.color.accent(is_dark);
        let pill_fg = ws.color.pill_fg(is_dark);
        let on_edit = callbacks.on_edit_workspace.clone();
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
            .on_click(move |_, window, cx| on_edit(ws_id.clone(), window, cx))
    });

    let on_create_ws_header = callbacks.on_create_workspace.clone();

    h_flex()
        .id("hub")
        .debug_selector(|| "hub".into())
        .size_full()
        .overflow_hidden()
        .bg(colors.background)
        .text_color(colors.foreground)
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
                        .py(rems(2.0))
                        .gap(rems(1.75))
                        .child(
                            v_flex()
                                .id("hub-intro")
                                .gap(rems(1.0))
                                .pb(rems(1.25))
                                .border_b_1()
                                .border_color(colors.border)
                                .child(
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap(rems(1.0))
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_3()
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .size(rems(2.75))
                                                        .flex_shrink_0()
                                                        .rounded(theme.radius_lg)
                                                        .bg(colors.group_box)
                                                        .text_color(colors.primary)
                                                        .child(
                                                            Icon::new(IconName::LayoutDashboard)
                                                                .size_5(),
                                                        ),
                                                )
                                                .child(
                                                    v_flex()
                                                        .min_w_0()
                                                        .gap(px(2.0))
                                                        .child(
                                                            div()
                                                                .text_lg()
                                                                .font_semibold()
                                                                .child(
                                                                    crate::t!("hub.title")
                                                                        .to_string(),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(colors.muted_foreground)
                                                                .child(
                                                                    crate::t!("hub.subtitle")
                                                                        .to_string(),
                                                                ),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .flex_wrap()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    Button::new("hub-open")
                                                        .icon(Icon::new(IconName::FolderOpen))
                                                        .label(crate::t!("hub.open").to_string())
                                                        .primary()
                                                        .disabled(busy)
                                                        .on_click(move |e, w, cx| {
                                                            on_open_picker(e, w, cx)
                                                        }),
                                                )
                                                .child(
                                                    Button::new("hub-open-workspace")
                                                        .icon(Icon::new(IconName::FolderGit2))
                                                        .label(
                                                            crate::t!("hub.open_workspace")
                                                                .to_string(),
                                                        )
                                                        .outline()
                                                        .disabled(busy)
                                                        .on_click(move |e, w, cx| {
                                                            on_open_workspace(e, w, cx)
                                                        }),
                                                )
                                                .child(
                                                    Button::new("hub-new-workspace")
                                                        .icon(Icon::new(IconName::Plus))
                                                        .label(
                                                            crate::t!("workspace.new").to_string(),
                                                        )
                                                        .outline()
                                                        .disabled(busy)
                                                        .on_click(move |e, w, cx| {
                                                            on_create_workspace(e, w, cx)
                                                        }),
                                                )
                                                .child(
                                                    Button::new("hub-clone")
                                                        .icon(Icon::new(IconName::Download))
                                                        .label(crate::t!("hub.clone").to_string())
                                                        .outline()
                                                        .disabled(busy)
                                                        .on_click(move |e, w, cx| {
                                                            on_clone_repo(e, w, cx)
                                                        }),
                                                )
                                                .child(
                                                    Button::new("hub-init")
                                                        .icon(Icon::new(IconName::FolderPlus))
                                                        .label(crate::t!("hub.init").to_string())
                                                        .outline()
                                                        .disabled(busy)
                                                        .on_click(move |e, w, cx| {
                                                            on_init_repo(e, w, cx)
                                                        }),
                                                ),
                                        ),
                                )
                                .when_some(props.busy_message, |this, message| {
                                    this.child(
                                        h_flex()
                                            .items_center()
                                            .gap(rems(0.5))
                                            .text_xs()
                                            .text_color(colors.muted_foreground)
                                            .child(message.to_owned()),
                                    )
                                })
                                .when_some(props.open_error, |this, error| {
                                    this.child(Alert::error(
                                        "hub-open-error",
                                        crate::t!("hub.open_error", error = error).to_string(),
                                    ))
                                }),
                        )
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
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_semibold()
                                                        .child(
                                                            crate::t!("hub.recent").to_string(),
                                                        ),
                                                )
                                                .when_some(single_workspace_chip, |row, chip| {
                                                    row.child(chip)
                                                }),
                                        )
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
        )
        .into_any_element()
}

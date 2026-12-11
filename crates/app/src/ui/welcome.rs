use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::empty::{Empty, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, SharedString, Window, div, px, rems};

use crate::HubSection;
use crate::workspaces::{GroupedRepositories, Workspace};

pub(crate) struct WelcomeProps<'a> {
    pub(crate) active_section: HubSection,
    pub(crate) activity_content: Option<AnyElement>,
    pub(crate) recent: Vec<PathBuf>,
    pub(crate) workspaces: Vec<Workspace>,
    pub(crate) should_group: bool,
    pub(crate) grouped: GroupedRepositories,
    pub(crate) open_error: Option<&'a str>,
    pub(crate) busy_message: Option<&'a str>,
}

pub(crate) struct WelcomeCallbacks {
    pub(crate) on_select_section: Rc<dyn Fn(HubSection, &mut Window, &mut App)>,
    pub(crate) on_open_picker: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub(crate) on_clone_repo: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub(crate) on_init_repo: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub(crate) on_open_workspace: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub(crate) on_create_workspace: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    pub(crate) on_open_repo: Rc<dyn Fn(PathBuf, &mut Window, &mut App)>,
    pub(crate) on_toggle_workspace: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub(crate) on_open_workspace_all: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub(crate) on_edit_workspace: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub(crate) on_delete_workspace: Rc<dyn Fn(String, &mut Window, &mut App)>,
}

fn render_repo_row(
    id_prefix: &str,
    path: PathBuf,
    on_open_repo: Rc<dyn Fn(PathBuf, &mut Window, &mut App)>,
    cx: &App,
) -> impl IntoElement {
    let colors = cx.theme().clone();
    let full_path = path.display().to_string();
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned();
    let id = format!("{id_prefix}:{full_path}");
    let accessibility_label = format!("{name}\n{full_path}");
    let tooltip = SharedString::from(full_path.clone());

    Button::new(id)
        .accessibility_label(accessibility_label)
        .tooltip(tooltip)
        .ghost()
        .w_full()
        .h(rems(4.0))
        .justify_start()
        .px(rems(1.5))
        .rounded(colors.radius)
        .child(
            Icon::new(IconName::FolderGit2)
                .size_5()
                .text_color(colors.muted_foreground),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(rems(0.2))
                .child(div().text_sm().font_medium().truncate().child(name))
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .truncate()
                        .child(full_path),
                ),
        )
        .child(
            Icon::new(IconName::ChevronRight)
                .size_4()
                .text_color(colors.muted_foreground),
        )
        .on_click(move |_, window, cx| on_open_repo(path.clone(), window, cx))
}

pub(crate) fn render(
    props: WelcomeProps<'_>,
    callbacks: WelcomeCallbacks,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme().clone();
    let colors = theme.colors;
    let is_dark = theme.is_dark();
    let busy = props.busy_message.is_some();

    let on_select_workspaces = callbacks.on_select_section.clone();
    let on_select_activity = callbacks.on_select_section.clone();
    let on_open_picker = callbacks.on_open_picker.clone();
    let on_clone_repo = callbacks.on_clone_repo.clone();
    let on_init_repo = callbacks.on_init_repo.clone();
    let on_open_workspace = callbacks.on_open_workspace.clone();
    let on_create_workspace = callbacks.on_create_workspace.clone();

    let hub_nav = h_flex()
        .id("hub-section-nav")
        .w_full()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap_2()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(colors.border)
        .bg(colors.tab_bar)
        .child(
            Button::new("hub-nav-workspaces")
                .icon(Icon::new(IconName::LayoutDashboard))
                .label(crate::t!("welcome.tab").to_string())
                .small()
                .when(props.active_section == HubSection::Workspaces, |b| b.primary())
                .when(props.active_section != HubSection::Workspaces, |b| b.ghost())
                .on_click(move |_, window, cx| {
                    on_select_workspaces(HubSection::Workspaces, window, cx);
                }),
        )
        .child(
            Button::new("hub-nav-activity")
                .icon(Icon::new(IconName::Activity))
                .label(crate::t!("activity.tab").to_string())
                .small()
                .when(props.active_section == HubSection::Activity, |b| b.primary())
                .when(props.active_section != HubSection::Activity, |b| b.ghost())
                .on_click(move |_, window, cx| {
                    on_select_activity(HubSection::Activity, window, cx);
                }),
        );

    if props.active_section == HubSection::Activity {
        return v_flex()
            .id("welcome")
            .debug_selector(|| "welcome".into())
            .size_full()
            .overflow_hidden()
            .bg(colors.background)
            .text_color(colors.foreground)
            .child(hub_nav)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .children(props.activity_content),
            )
            .into_any_element();
    }

    let repo_section = if props.should_group {
        let mut sections = v_flex().id("welcome-workspace-groups").gap(rems(1.0));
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
                .id(SharedString::from(format!("welcome-workspace-header:{ws_id}")))
                .w_full()
                .items_center()
                .justify_between()
                .px(rems(1.0))
                .py(rems(0.65))
                .bg(soft_bg)
                .border_b_1()
                .border_color(if collapsed {
                    gpui_kit::transparent_black()
                } else {
                    colors.border
                })
                .child(
                    h_flex()
                        .id(SharedString::from(format!("welcome-workspace-toggle:{ws_id}")))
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
                                Button::new(SharedString::from(format!("welcome-ws-open-all:{ws_id}")))
                                    .ghost()
                                    .xsmall()
                                    .label(crate::t!("workspace.open_all").to_string())
                                    .on_click(move |_, window, cx| {
                                        on_open_all(open_all_id.clone(), window, cx);
                                    }),
                            )
                        })
                        .child(
                            Button::new(SharedString::from(format!("welcome-ws-edit:{ws_id}")))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::Settings))
                                .tooltip(crate::t!("workspace.edit").to_string())
                                .on_click(move |_, window, cx| {
                                    on_edit(edit_id.clone(), window, cx);
                                }),
                        )
                        .child(
                            Button::new(SharedString::from(format!("welcome-ws-delete:{ws_id}")))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::Close))
                                .tooltip(crate::t!("workspace.delete").to_string())
                                .on_click(move |_, window, cx| {
                                    on_delete(delete_id.clone(), window, cx);
                                }),
                        ),
                );

            let card = v_flex()
                .id(SharedString::from(format!("welcome-workspace-card:{ws_id}")))
                .w_full()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(colors.border)
                .overflow_hidden()
                .child(header)
                .when(!collapsed, |card| {
                    if group.repositories.is_empty() {
                        card.child(
                            div()
                                .px(rems(1.5))
                                .py(rems(1.0))
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(crate::t!("workspace.empty_group").to_string()),
                        )
                    } else {
                        card.child(
                            v_flex()
                                .p(rems(0.5))
                                .gap(rems(0.25))
                                .children(group.repositories.into_iter().map(|path| {
                                    let prefix = format!("welcome-ws-{ws_id}");
                                    render_repo_row(
                                        &prefix,
                                        path,
                                        callbacks.on_open_repo.clone(),
                                        cx,
                                    )
                                    .into_any_element()
                                })),
                        )
                    }
                });

            sections = sections.child(card);
        }

        if !props.grouped.ungrouped.is_empty() {
            let ungrouped_card = v_flex()
                .id("welcome-workspace-ungrouped")
                .w_full()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(colors.border)
                .overflow_hidden()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .px(rems(1.0))
                        .py(rems(0.65))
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
                                        count = props.grouped.ungrouped.len()
                                    )
                                    .to_string(),
                                ),
                        ),
                )
                .child(
                    v_flex()
                        .p(rems(0.5))
                        .gap(rems(0.25))
                        .children(props.grouped.ungrouped.into_iter().take(20).map(|path| {
                            render_repo_row(
                                "welcome-ungrouped",
                                path,
                                callbacks.on_open_repo.clone(),
                                cx,
                            )
                        })),
                );
            sections = sections.child(ungrouped_card);
        }

        sections.into_any_element()
    } else {
        let recent_count = props.recent.len().min(20);
        if recent_count == 0 {
            Empty::new()
                .header(
                    EmptyHeader::new()
                        .media(
                            EmptyMedia::new()
                                .with_variant(EmptyMediaVariant::Icon)
                                .child(Icon::new(IconName::FolderGit2)),
                        )
                        .title(EmptyTitle::new().child(crate::t!("welcome.empty_recent").to_string())),
                )
                .into_any_element()
        } else {
            v_flex()
                .id("welcome-recent-list")
                .gap(rems(0.5))
                .children(props.recent.into_iter().take(20).map(|path| {
                    render_repo_row("welcome-recent", path, callbacks.on_open_repo.clone(), cx)
                }))
                .into_any_element()
        }
    };

    let single_workspace_chip = (props.workspaces.len() == 1).then(|| {
        let ws = props.workspaces[0].clone();
        let ws_id = ws.id.clone();
        let accent = ws.color.accent(is_dark);
        let pill_fg = ws.color.pill_fg(is_dark);
        let on_edit = callbacks.on_edit_workspace.clone();
        Button::new("welcome-single-workspace-chip")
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

    v_flex()
        .id("welcome")
        .debug_selector(|| "welcome".into())
        .size_full()
        .overflow_hidden()
        .bg(colors.background)
        .text_color(colors.foreground)
        .child(hub_nav)
        .child(
            v_flex()
                .id("welcome-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .child(
                    v_flex()
                        .id("welcome-content")
                        .w_full()
                        .max_w(rems(46.0))
                        .mx_auto()
                        .p(rems(4.0))
                        .gap(rems(3.5))
                        .child(
                            v_flex()
                                .id("welcome-intro")
                                .items_center()
                                .gap(rems(1.5))
                                .text_center()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(rems(4.5))
                                        .rounded(theme.radius_lg)
                                        .bg(colors.group_box)
                                        .text_color(colors.primary)
                                        .child(Icon::new(IconName::LayoutDashboard).size_6()),
                                )
                                .child(
                                    div()
                                        .text_2xl()
                                        .font_semibold()
                                        .child(crate::t!("welcome.title").to_string()),
                                )
                                .child(
                                    div()
                                        .max_w(rems(32.0))
                                        .text_sm()
                                        .text_color(colors.muted_foreground)
                                        .child(crate::t!("welcome.subtitle").to_string()),
                                )
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_center()
                                        .gap(rems(0.75))
                                        .mt(rems(0.75))
                                        .child(
                                            Button::new("welcome-open")
                                                .icon(Icon::new(IconName::FolderOpen))
                                                .label(crate::t!("welcome.open").to_string())
                                                .primary()
                                                .large()
                                                .disabled(busy)
                                                .on_click(move |e, w, cx| on_open_picker(e, w, cx)),
                                        )
                                        .child(
                                            Button::new("welcome-open-workspace")
                                                .icon(Icon::new(IconName::FolderGit2))
                                                .label(
                                                    crate::t!("welcome.open_workspace").to_string(),
                                                )
                                                .outline()
                                                .large()
                                                .disabled(busy)
                                                .on_click(move |e, w, cx| {
                                                    on_open_workspace(e, w, cx)
                                                }),
                                        )
                                        .child(
                                            Button::new("welcome-new-workspace")
                                                .icon(Icon::new(IconName::Plus))
                                                .label(crate::t!("workspace.new").to_string())
                                                .outline()
                                                .large()
                                                .disabled(busy)
                                                .on_click(move |e, w, cx| {
                                                    on_create_workspace(e, w, cx)
                                                }),
                                        )
                                        .child(
                                            Button::new("welcome-clone")
                                                .icon(Icon::new(IconName::Download))
                                                .label(crate::t!("welcome.clone").to_string())
                                                .outline()
                                                .large()
                                                .disabled(busy)
                                                .on_click(move |e, w, cx| on_clone_repo(e, w, cx)),
                                        )
                                        .child(
                                            Button::new("welcome-init")
                                                .icon(Icon::new(IconName::FolderPlus))
                                                .label(crate::t!("welcome.init").to_string())
                                                .outline()
                                                .large()
                                                .disabled(busy)
                                                .on_click(move |e, w, cx| on_init_repo(e, w, cx)),
                                        ),
                                )
                                .when_some(props.busy_message, |this, message| {
                                    this.child(
                                        h_flex()
                                            .items_center()
                                            .justify_center()
                                            .gap(rems(0.5))
                                            .text_sm()
                                            .text_color(colors.muted_foreground)
                                            .child(message.to_owned()),
                                    )
                                })
                                .child(
                                    h_flex()
                                        .items_center()
                                        .justify_center()
                                        .gap(rems(1.0))
                                        .text_color(colors.muted_foreground)
                                        .child(Icon::new(IconName::ArrowDownToLine).size_4())
                                        .child(crate::t!("welcome.drop_hint").to_string()),
                                )
                                .when_some(props.open_error, |this, error| {
                                    this.child(Alert::error(
                                        "welcome-open-error",
                                        crate::t!("welcome.open_error", error = error).to_string(),
                                    ))
                                }),
                        )
                        .child(
                            v_flex()
                                .id("welcome-recent")
                                .gap(rems(1.25))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_medium()
                                                        .child(
                                                            crate::t!("welcome.recent").to_string(),
                                                        ),
                                                )
                                                .when_some(single_workspace_chip, |row, chip| {
                                                    row.child(chip)
                                                }),
                                        )
                                        .child(
                                            Button::new("welcome-recent-new-workspace")
                                                .ghost()
                                                .xsmall()
                                                .icon(Icon::new(IconName::Plus))
                                                .label(crate::t!("workspace.new").to_string())
                                                .on_click(move |e, w, cx| {
                                                    on_create_ws_header(e, w, cx)
                                                }),
                                        ),
                                )
                                .child(repo_section),
                        ),
                ),
        )
        .into_any_element()
}

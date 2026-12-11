use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::empty::{Empty, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClickEvent, SharedString, Window, div, rems};

pub(crate) struct WelcomeProps<'a> {
    pub(crate) recent: Vec<PathBuf>,
    pub(crate) open_error: Option<&'a str>,
    pub(crate) busy_message: Option<&'a str>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render(
    props: WelcomeProps<'_>,
    on_open_picker: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_clone_repo: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_init_repo: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_open_workspace: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_open_activity: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_open_repo: impl Fn(PathBuf, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> impl IntoElement {
    let colors = cx.theme().clone();
    let recent_count = props.recent.len().min(20);
    let busy = props.busy_message.is_some();

    div()
        .id("welcome")
        .debug_selector(|| "welcome".into())
        .size_full()
        .overflow_hidden()
        .bg(colors.background)
        .text_color(colors.foreground)
        .child(
            v_flex()
                .id("welcome-scroll")
                .size_full()
                .overflow_y_scrollbar()
                .child(
                    v_flex()
                        .id("welcome-content")
                        .w_full()
                        .max_w(rems(42.0))
                        .mx_auto()
                        .p(rems(6.0))
                        .gap(rems(6.0))
                        .child(
                            v_flex()
                                .id("welcome-intro")
                                .items_center()
                                .gap(rems(2.0))
                                .text_center()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(rems(5.0))
                                        .rounded(colors.radius_lg)
                                        .bg(colors.group_box)
                                        .text_color(colors.primary)
                                        .child(Icon::new(IconName::FolderGit2).size_6()),
                                )
                                .child(
                                    div()
                                        .text_2xl()
                                        .font_semibold()
                                        .child(crate::t!("welcome.title").to_string()),
                                )
                                .child(
                                    div()
                                        .max_w(rems(30.0))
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
                                        .mt(rems(1.0))
                                        .child(
                                            Button::new("welcome-open")
                                                .icon(Icon::new(IconName::FolderOpen))
                                                .label(crate::t!("welcome.open").to_string())
                                                .primary()
                                                .large()
                                                .disabled(busy)
                                                .on_click(on_open_picker),
                                        )
                                        .child(
                                            Button::new("welcome-clone")
                                                .icon(Icon::new(IconName::Download))
                                                .label(crate::t!("welcome.clone").to_string())
                                                .outline()
                                                .large()
                                                .disabled(busy)
                                                .on_click(on_clone_repo),
                                        )
                                        .child(
                                            Button::new("welcome-init")
                                                .icon(Icon::new(IconName::FolderPlus))
                                                .label(crate::t!("welcome.init").to_string())
                                                .outline()
                                                .large()
                                                .disabled(busy)
                                                .on_click(on_init_repo),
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
                                                .on_click(on_open_workspace),
                                        )
                                        .child(
                                            Button::new("welcome-activity")
                                                .icon(Icon::new(IconName::Activity))
                                                .label(crate::t!("welcome.activity").to_string())
                                                .outline()
                                                .large()
                                                .disabled(busy)
                                                .on_click(on_open_activity),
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
                                .gap(rems(2.0))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_medium()
                                        .child(crate::t!("welcome.recent").to_string()),
                                )
                                .child(if recent_count == 0 {
                                    Empty::new()
                                        .header(
                                            EmptyHeader::new()
                                                .media(
                                                    EmptyMedia::new()
                                                        .with_variant(EmptyMediaVariant::Icon)
                                                        .child(Icon::new(IconName::FolderGit2)),
                                                )
                                                .title(EmptyTitle::new().child(
                                                    crate::t!("welcome.empty_recent").to_string(),
                                                )),
                                        )
                                        .into_any_element()
                                } else {
                                    v_flex()
                                        .id("welcome-recent-list")
                                        .gap(rems(0.5))
                                        .children(props.recent.into_iter().take(20).map(|path| {
                                            let full_path = path.display().to_string();
                                            let name = path
                                                .file_name()
                                                .unwrap_or(path.as_os_str())
                                                .to_string_lossy()
                                                .into_owned();
                                            let id = format!("welcome-recent:{full_path}");
                                            let accessibility_label =
                                                format!("{name}\n{full_path}");
                                            let tooltip = SharedString::from(full_path.clone());
                                            let on_open_repo = on_open_repo.clone();

                                            Button::new(id)
                                                .accessibility_label(accessibility_label)
                                                .tooltip(tooltip)
                                                .ghost()
                                                .w_full()
                                                .h(rems(4.5))
                                                .justify_start()
                                                .px(rems(2.0))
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
                                                        .gap(rems(0.25))
                                                        .child(
                                                            div()
                                                                .text_sm()
                                                                .font_medium()
                                                                .truncate()
                                                                .child(name),
                                                        )
                                                        .child(
                                                            div()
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
                                                .on_click(move |_, window, cx| {
                                                    on_open_repo(path.clone(), window, cx)
                                                })
                                        }))
                                        .into_any_element()
                                }),
                        ),
                ),
        )
}

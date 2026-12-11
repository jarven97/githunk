use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::empty::{Empty, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{ClickEvent, SharedString, div, rems};

use crate::GitHunk;

pub(crate) fn render(
    app: &GitHunk,
    cx: &mut gpui_kit::Context<GitHunk>,
    _window: &mut gpui_kit::Window,
) -> impl IntoElement {
    let colors = cx.theme().clone();
    let recent = app.tab_state.recent_repositories.paths();
    let recent_count = recent.len().min(20);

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
                                    Button::new("welcome-open")
                                        .icon(Icon::new(IconName::FolderOpen))
                                        .label(crate::t!("welcome.open").to_string())
                                        .primary()
                                        .large()
                                        .mt(rems(1.0))
                                        .on_click(cx.listener(
                                            |app, _: &ClickEvent, window, cx| {
                                                app.open_picker(window, cx)
                                            },
                                        )),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .justify_center()
                                        .gap(rems(1.0))
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(Icon::new(IconName::ArrowDownToLine).size_4())
                                        .child(crate::t!("welcome.drop_hint").to_string()),
                                )
                                .when_some(app.tab_state.open_error.as_deref(), |this, error| {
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
                                        .children(recent.into_iter().take(20).map(|path| {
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
                                                .on_click(cx.listener(
                                                    move |app, _: &ClickEvent, _, cx| {
                                                        app.open_repository(path.clone(), cx)
                                                    },
                                                ))
                                        }))
                                        .into_any_element()
                                }),
                        ),
                ),
        )
}

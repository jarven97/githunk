use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, FontWeight, SharedString, div, px};

/// Connection status displayed in the unified StatusBar remote indicator slot
/// (always shown in Web mode; shown in Desktop when accessing a remote server).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteStatusKind {
    Disconnected,
    Connecting,
    Connected,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteConnectionBadge {
    pub kind: RemoteStatusKind,
    pub label: SharedString,
    pub detail: Option<SharedString>,
}

/// Renders the shared StatusBar remote connection indicator used identically by
/// `apps/web` and `apps/desktop` (when connected to a remote repository).
pub fn render_remote_status_badge(badge: &RemoteConnectionBadge, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    let dot_color = match badge.kind {
        RemoteStatusKind::Connected => colors.success,
        RemoteStatusKind::Connecting => colors.warning,
        RemoteStatusKind::Error => colors.danger,
        RemoteStatusKind::Disconnected => colors.muted_foreground,
    };
    let text_color = match badge.kind {
        RemoteStatusKind::Error => colors.danger,
        _ => colors.foreground,
    };

    h_flex()
        .id("status-bar-remote-connection")
        .debug_selector(|| "status-bar-remote-connection".into())
        .h(px(20.0))
        .px_2()
        .items_center()
        .gap_1p5()
        .rounded_sm()
        .bg(colors.secondary)
        .border_1()
        .border_color(colors.border)
        .child(div().size(px(6.0)).rounded_full().bg(dot_color))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(text_color)
                .truncate()
                .max_w(px(220.0))
                .child(badge.label.clone()),
        )
        .when_some(badge.detail.clone(), |row, detail| {
            row.child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .truncate()
                    .max_w(px(240.0))
                    .child(detail),
            )
        })
        .into_any_element()
}

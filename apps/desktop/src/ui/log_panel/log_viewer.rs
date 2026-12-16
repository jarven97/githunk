use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Disableable, Icon, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, div, px, relative};

pub(super) struct LogViewerFilterTab {
    pub(super) selector: &'static str,
    pub(super) label: String,
}

pub(super) struct LogViewerProps {
    pub(super) id_prefix: &'static str,
    pub(super) filter_tabs: Vec<LogViewerFilterTab>,
    pub(super) selected_filter: usize,
    pub(super) copy_selector: &'static str,
    pub(super) clear_selector: &'static str,
    pub(super) open_dir_selector: &'static str,
    pub(super) copy_enabled: bool,
    pub(super) clear_enabled: bool,
    pub(super) disk_log_dir: Option<PathBuf>,
    pub(super) empty_message: String,
    pub(super) is_empty: bool,
    pub(super) body: AnyElement,
    pub(super) colors: ThemeColor,
}

pub(super) type FilterSelectCallback = Rc<dyn Fn(usize, &mut App)>;
pub(super) type LogActionCallback = Rc<dyn Fn(&mut App)>;
pub(super) type OpenDirCallback = Rc<dyn Fn(&PathBuf)>;

pub(super) struct LogViewerCallbacks {
    pub(super) on_select_filter: FilterSelectCallback,
    pub(super) on_copy_all: LogActionCallback,
    pub(super) on_clear: LogActionCallback,
    pub(super) on_open_dir: OpenDirCallback,
}

/// Standalone reusable log viewer component shared by Repo Log and App Log.
///
/// Renders a compact per-tab sub-toolbar (filter tabs on the left, copy / clear
/// / open-directory actions on the right) above a virtualized scrollable log list.
pub(super) fn render_log_viewer(
    props: LogViewerProps,
    callbacks: LogViewerCallbacks,
) -> AnyElement {
    let colors = props.colors;
    let on_select_filter = callbacks.on_select_filter;
    let on_copy_all = callbacks.on_copy_all;
    let on_clear = callbacks.on_clear;
    let on_open_dir = callbacks.on_open_dir;

    let filter_bar = TabBar::new(ElementId::Name(
        format!("{}-filter-tabs", props.id_prefix).into(),
    ))
    .segmented()
    .small()
    .selected_index(props.selected_filter)
    .on_click(move |ix, _, cx| on_select_filter(*ix, cx))
    .children(props.filter_tabs.into_iter().map(|tab| {
        let selector = tab.selector;
        Tab::new().aria_label(tab.label.clone()).child(
            div()
                .debug_selector(move || selector.into())
                .child(tab.label),
        )
    }));

    let mut right_actions = vec![
        div()
            .debug_selector(move || props.copy_selector.into())
            .child(
                Button::new(props.copy_selector)
                    .icon(Icon::new(AssetIconName::Copy).size_3p5())
                    .label(crate::t!("log_panel.copy_all").to_string())
                    .small()
                    .ghost()
                    .disabled(!props.copy_enabled)
                    .on_click(move |_, _, cx| on_copy_all(cx)),
            )
            .into_any_element(),
        div()
            .debug_selector(move || props.clear_selector.into())
            .child(
                Button::new(props.clear_selector)
                    .icon(Icon::new(AssetIconName::Ban).size_3p5())
                    .label(crate::t!("log_panel.clear").to_string())
                    .small()
                    .ghost()
                    .disabled(!props.clear_enabled)
                    .on_click(move |_, _, cx| on_clear(cx)),
            )
            .into_any_element(),
    ];

    if let Some(dir) = props.disk_log_dir {
        let open_dir_selector = props.open_dir_selector;
        right_actions.push(
            div()
                .debug_selector(move || open_dir_selector.into())
                .child(
                    Button::new(open_dir_selector)
                        .icon(Icon::new(AssetIconName::FolderOpen).size_3p5())
                        .small()
                        .ghost()
                        .tooltip(dir.display().to_string())
                        .on_click(move |_, _, _| on_open_dir(&dir)),
                )
                .into_any_element(),
        );
    }

    let toolbar = div()
        .id(ElementId::Name(
            format!("{}-subtoolbar", props.id_prefix).into(),
        ))
        .h_8()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .border_b_1()
        .border_color(colors.border.opacity(0.6))
        .bg(colors.sidebar.opacity(0.45))
        .child(filter_bar)
        .child(div().flex().items_center().gap_1().children(right_actions));

    let body = if props.is_empty {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px_4()
            .text_color(colors.muted_foreground)
            .child(props.empty_message)
            .into_any_element()
    } else {
        props.body
    };

    div()
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .min_w_0()
        .child(toolbar)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .relative()
                .overflow_hidden()
                .child(body),
        )
        .into_any_element()
}

pub(super) fn log_panel_skeleton(selector: &'static str) -> AnyElement {
    div()
        .debug_selector(move || selector.into())
        .size_full()
        .flex()
        .flex_col()
        .gap_1()
        .px_3()
        .py_1p5()
        .children((0..8).map(|row| {
            let width = 0.45 + ((row * 3) % 5) as f32 * 0.1;
            div()
                .h(px(20.0))
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Skeleton::new()
                        .w(px(52.0))
                        .h(px(12.0))
                        .rounded_sm()
                        .secondary(),
                )
                .child(Skeleton::new().w(px(36.0)).h(px(12.0)).rounded_sm())
                .child(
                    Skeleton::new()
                        .w(relative(width))
                        .h(px(12.0))
                        .rounded_sm()
                        .secondary(),
                )
        }))
        .into_any_element()
}
